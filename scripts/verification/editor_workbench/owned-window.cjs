'use strict';
// Only the installed Companion obtains the source and review. The observer
// rechecks their already open models by URI after access is withdrawn.
const vscode = require('vscode');
const {createHash} = require('node:crypto');
const fs = require('node:fs/promises');
const path = require('node:path');
const {isDeepStrictEqual: same} = require('node:util');

const {window, workspace, ViewColumn} = vscode;
const sha = text => createHash('sha256').update(text, 'utf8').digest('hex');
const command = id => vscode.commands.executeCommand(id);
const clean = doc => !doc.isClosed && !doc.isDirty && workspace.textDocuments.includes(doc);
const points = ({anchor,active}) => [anchor.line,anchor.character,active.line,active.character];
const keyword = 'ПодключитьВнешнююКомпоненту';
const hidden = 'Документ недоступен. После восстановления доступа откройте его заново.';
const denied = 'PROJECT_FORBIDDEN';
const windows = process.platform === 'win32';
let stage = 'ENV';

function check(ok) {
  if (!ok) throw new Error(stage);
}

// VS Code can lowercase a drive letter when it constructs an extension URI.
// Keep every other path component exact, including case and spelling.
function drivePath(value) {
  check(typeof value === 'string' && /^[a-z]:\\/i.test(value) && path.resolve(value) === value &&
    !/[:"<>|?*\x00-\x1f]/.test(value.slice(2)) && !/[. ](?:\\|$)/.test(value));
  return value[0].toUpperCase()+value.slice(1);
}

async function directory(expected, ...aliases) {
  const target = drivePath(expected);
  let identity;
  for (const item of new Set([expected, ...aliases])) {
    check(drivePath(item) === target);
    const stat = await fs.lstat(item, {bigint:true});
    check(stat.isDirectory() && !stat.isSymbolicLink() && stat.ino !== 0n &&
      drivePath(await fs.realpath(item)) === target);
    const current = [stat.dev, stat.ino];
    if (identity) check(same(identity, current));
    identity = current;
  }
  return identity;
}

function extensionPaths(item) {
  const uri = item.extensionUri;
  check(uri.scheme === 'file' && !uri.authority && !uri.query && !uri.fragment);
  return [item.extensionPath, uri.fsPath];
}

async function privateWindow(context) {
  check(context.extensionMode === vscode.ExtensionMode.Development &&
    context.extension.id === 'rentgen.owned-window-observer' &&
    vscode.env.uiKind === vscode.UIKind.Desktop && vscode.env.remoteName === undefined &&
    !workspace.workspaceFolders?.length && !workspace.workspaceFile);
  const base = path.dirname(drivePath(__dirname));
  check(path.basename(base) === 'desktop' && path.basename(__dirname) === 'observer');
  const user = path.join(base, 'editor-user');
  const storage = context.globalStorageUri;
  check(['file', 'vscode-userdata'].includes(storage.scheme) && !storage.authority &&
    !storage.query && !storage.fragment);
  const relative = path.relative(user, drivePath(storage.fsPath));
  check(!path.isAbsolute(relative) && !relative.split(path.sep).includes('..') &&
    path.basename(relative) === context.extension.id);
  return [await directory(base), await directory(user), await directory(__dirname, ...extensionPaths(context))];
}

async function installedWindows(extension, root, version) {
  const extensions = path.join(path.dirname(__dirname), 'extensions');
  await directory(extensions);
  return directory(path.join(extensions, 'rentgen.project-companion-'+version), root, ...extensionPaths(extension));
}

function focus(active, ...editors) {
  const visible = window.visibleTextEditors;
  check(window.activeTextEditor === active && visible.length === editors.length);
  check(editors.every((editor,i) => visible.includes(editor) && editor.viewColumn === i+1 && clean(editor.document)));
  return window.activeTextEditor.viewColumn;
}

// Subscribe before the command. An event may precede its reply, and a local
// selection setter alone does not prove the workbench received the change.
async function observe(listen, matches, act) {
  let signal, timer;
  const event = new Promise(resolve => {signal = resolve;});
  const listener = listen(change => {if (matches(change)) signal(true);});
  try {
    const result = await act();
    timer = setTimeout(() => signal(false), 5000);
    check(await event);
    return result;
  } finally {
    clearTimeout(timer);
    listener.dispose();
  }
}

async function run() {
  const root = process.env.RENTGEN_WINDOW_EXTENSION;
  check((windows || process.platform === 'linux') && process.arch === 'x64' && vscode.env.uiKind === vscode.UIKind.Desktop);
  check(path.isAbsolute(root) && workspace.isTrusted);
  if (windows) check(vscode.version === '1.135.0');
  else check(await fs.realpath(root) === root);
  stage = 'EXTENSION';
  const id = 'rentgen.project-companion';
  const extension = vscode.extensions.getExtension(id);
  const installed = extension?.id === id && extension.extensionUri.scheme === 'file' &&
    (windows ? drivePath(extension.extensionPath) === drivePath(root) : extension.extensionPath === root);
  check(installed && !workspace.workspaceFolders?.length && !workspace.workspaceFile);
  const api_version = vscode.version, companion_version = extension.packageJSON.version;
  check([api_version, companion_version].every(value => typeof value === 'string' && /^\d+\.\d+\.\d+$/.test(value)));
  const identity = windows && await installedWindows(extension, root, companion_version);
  stage = 'ACTIVATE';
  const api = extension.isActive ? extension.exports : await extension.activate();
  const active = extension.isActive;
  check(active && same(api, {ready:false, ownedReview:true}));

  stage = 'SOURCE';
  await command('rentgen.openOwnedSource');
  const source = window.activeTextEditor;
  check(source?.document.uri.scheme === 'rentgen-owned-source' && source.viewColumn === ViewColumn.One);
  const focused = [focus(source, source)];
  const sourceVersion = source.document.version;
  const source_sha256 = sha(source.document.getText());
  // rust/platform-research/fixtures/attached.bsl, UTF-8, including its final LF.
  check(source_sha256 === 'dce01a94772589fd05fa57ade1768d5eb3f47e94384ee43e097d4a1c5c76c420');

  const selections = [];
  async function selected(expected, act) {
    await observe(window.onDidChangeTextEditorSelection, event => event.textEditor === source &&
      event.selections.length === 1 && same(points(event.selections[0]), expected), act);
    const actual = points(source.selection);
    check(source.selections.length === 1 && same(actual, expected) && source.document.version === sourceVersion);
    selections.push(actual);
  }
  stage = 'SELECT';
  const call = [8,27,8,17];
  await selected(call, () => {source.selection = new vscode.Selection(...call);});
  focus(source, source);

  stage = 'COMPARE';
  await selected([1,4,1,4+keyword.length], () => command('rentgen.compareOwnedComponent'));
  const review = window.activeTextEditor;
  check(review?.document.uri.scheme === 'rentgen-owned-review' && review.viewColumn === ViewColumn.Two);
  focused.push(focus(review, source, review));
  check(source.document.getText(source.selection) === keyword);
  const columns = [source.viewColumn,review.viewColumn];
  const reviewVersion = review.document.version;
  if (windows) {
    // A visible editor may still be waiting for its initial viewport update.
    const visible = () => review.visibleRanges.some(range => range.start.line === 0 && range.end.line >= 7);
    for (let attempt=0; attempt<100 && !visible(); attempt++) {
      await new Promise(resolve => setTimeout(resolve, 50));
    }
    check(visible() && review.document.version === reviewVersion);
    focus(review, source, review);
  }
  const review_lines_sha256 = review.document.getText().split(/\r?\n/).map(line => {
    check(line.length > 0);
    return sha(line);
  });
  check(review_lines_sha256.length === 8);

  stage = 'RETURN';
  await selected(call, () => command('rentgen.returnToOwnedCall'));
  focused.push(focus(source, source, review));
  check(review.document.version === reviewVersion && sha(source.document.getText()) === source_sha256);

  stage = 'REOPEN';
  const docs = [source.document,review.document];
  const uris = docs.map(doc => doc.uri);
  const pending = new Set(docs);
  const revoked = await observe(workspace.onDidChangeTextDocument, ({document}) => {
    if (pending.has(document) && document.getText() === hidden) pending.delete(document);
    return !pending.size;
  }, async () => {
    const result = await command('rentgen.reopenOwnedReview');
    check(result === denied);
    stage = 'CONCEAL';
    return result;
  });
  focus(source, source, review);
  check(docs.every(doc => doc.getText() === hidden));
  const versions = docs.map(doc => doc.version);

  stage = 'RETRY';
  const retry = await command('rentgen.openOwnedSource').then(() => undefined, error => error?.message);
  check(retry === denied);
  for (const [i, uri] of uris.entries()) {
    check(clean(docs[i]));
    const cached = await workspace.openTextDocument(uri);
    check(cached === docs[i] && cached.version === versions[i] && cached.getText() === hidden);
  }
  focus(source, source, review);
  check(docs.every((doc,i) => doc.version === versions[i] && doc.getText() === hidden));
  if (windows) check(same(identity, await installedWindows(extension, root, companion_version)));
  return {schema:1, installed, active, api_version, companion_version, ready:api.ready, ownedReview:api.ownedReview, source_sha256,
    review_lines_sha256, columns, focus:focused, selections, revoked, retry,
    concealed_sha256:docs.map(doc => sha(doc.getText())), clean_open:docs.map(clean)};
}

async function record(context, identity) {
  const file = process.env.RENTGEN_WINDOW_RESULT;
  check(path.isAbsolute(file));
  if (windows) check(drivePath(file) === path.join(path.dirname(drivePath(__dirname)), 'observed.json'));
  let timer, receipt;
  try {
    const timeout = new Promise(resolve => {timer = setTimeout(() => resolve({error:'TIMEOUT'}), 60000);});
    receipt = await Promise.race([run(), timeout]);
  } catch {
    receipt = {error:stage};
  } finally {
    clearTimeout(timer);
  }
  if (windows) check(same(identity, await privateWindow(context)));
  await fs.writeFile(file, JSON.stringify(receipt)+'\n', {flag:'wx',mode:0o600});
}

async function observeWindow(context) {
  const identity = windows && await privateWindow(context);
  try {
    await record(context, identity);
  } finally {
    if (windows) check(same(identity, await privateWindow(context)));
    await command('workbench.action.quit');
  }
}

// Return from activation before shutdown so quit cannot wait on its own activation.
exports.activate = context => {
  void observeWindow(context).catch(() => undefined);
};
