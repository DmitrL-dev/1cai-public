'use strict';
// Run in the local Extension Host. Only the installed Companion opens documents.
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
let stage = 'ENV';

function check(ok) {
  if (!ok) throw new Error(stage);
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
  check(process.platform === 'linux' && process.arch === 'x64' && vscode.env.uiKind === vscode.UIKind.Desktop);
  check(path.isAbsolute(root) && await fs.realpath(root) === root && workspace.isTrusted);
  stage = 'EXTENSION';
  const id = 'rentgen.project-companion';
  const extension = vscode.extensions.getExtension(id);
  const installed = extension?.id === id && extension.extensionUri.scheme === 'file' && extension.extensionPath === root;
  check(installed && !workspace.workspaceFolders?.length && !workspace.workspaceFile);
  const api_version = vscode.version, companion_version = extension.packageJSON.version;
  check([api_version, companion_version].every(value => typeof value === 'string' && /^\d+\.\d+\.\d+$/.test(value)));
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
  focus(source, source, review);
  check(docs.every((doc,i) => doc.version === versions[i] && doc.getText() === hidden));
  return {schema:1, installed, active, api_version, companion_version, ready:api.ready, ownedReview:api.ownedReview, source_sha256,
    review_lines_sha256, columns, focus:focused, selections, revoked, retry,
    concealed_sha256:docs.map(doc => sha(doc.getText())), clean_open:docs.map(clean)};
}

async function record() {
  const file = process.env.RENTGEN_WINDOW_RESULT;
  check(path.isAbsolute(file));
  let timer, receipt;
  try {
    const timeout = new Promise(resolve => {timer = setTimeout(() => resolve({error:'TIMEOUT'}), 60000);});
    receipt = await Promise.race([run(), timeout]);
  } catch {
    receipt = {error:stage};
  } finally {
    clearTimeout(timer);
  }
  await fs.writeFile(file, JSON.stringify(receipt)+'\n', {flag:'wx',mode:0o600});
}

// Return from activation before shutdown so quit cannot wait on its own activation.
exports.activate = () => {
  void record().finally(() => command('workbench.action.quit')).catch(() => undefined);
};
