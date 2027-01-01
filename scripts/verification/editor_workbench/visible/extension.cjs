'use strict';
// Loaded only in a fresh, owned Theia profile. All UI changes use public
// editor APIs. The Companion VSIX and its activation event stay untouched.
const vscode = require('vscode');
const {showAndEdit} = require('./late-action.cjs');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const {createHash} = require('node:crypto');

const win = vscode.window, workspace = vscode.workspace;
const elapsed = () => Date.now() - Number(process.env.RENTGEN_START_MS);
const source = doc => doc?.uri.scheme === 'rentgen-view';
const active = editor => win.state.focused && win.activeTextEditor === editor &&
  win.visibleTextEditors.includes(editor) && !editor.document.isClosed;

async function show(doc, prior) {
  const initial = win.activeTextEditor;
  assert.ok(prior ? initial === prior && active(prior) && !prior.document.isDirty :
    !initial || initial.document === doc);
  assert.ok(!doc.isClosed && !doc.isDirty);
  const foreign = editor => editor && editor !== prior && editor.document !== doc;
  assert.ok(!win.visibleTextEditors.some(foreign));
  let displaced = false, timer;
  const watcher = win.onDidChangeActiveTextEditor(editor => {if (foreign(editor)) displaced = true;});
  const end = Date.now() + 2500;
  try {
    if (initial?.document !== doc) {
      try {
        const shown = await Promise.race([
          win.showTextDocument(doc, {preview:false}),
          new Promise((_, reject) => {timer = setTimeout(() => reject(new Error('VISIBLE_EDITOR_TIMEOUT')), 2500);})
        ]);
        assert.equal(shown?.document, doc);
      } catch (error) {
        // Theia can publish the active editor after this particular rejection.
        if (!error?.message?.startsWith('Failed to show text document ')) throw error;
      }
    }
    while (Date.now() < end) {
      const editor = win.activeTextEditor;
      assert.ok(!displaced && !foreign(editor) && !doc.isClosed && !doc.isDirty);
      if (editor?.document === doc && active(editor)) return editor;
      await new Promise(resolve => setTimeout(resolve, 20));
    }
    throw new Error('VISIBLE_EDITOR_TIMEOUT');
  } finally { clearTimeout(timer); watcher.dispose(); }
}

exports.activate = async context => {
  const state = {entry_ms:elapsed(), stage:'workspace', lost_focus:false,
    layout_changed:false, source_shown:false};
  const diagnostic = () => ({...state});
  try {
    const observeResult = await prepare(context, state);
    return Object.freeze({observeResult, diagnostic});
  } catch {
    // The probe requires observeResult. Expose a finite failure stage only.
    return Object.freeze({diagnostic});
  }
};

async function prepare(context, state) {
  const mode = process.env.RENTGEN_SHELL_TRIAL;
  assert.match(mode, /^visible-(?:[0-9]|1[01]|switch|late-edit)$/);
  assert.equal(vscode.env.appName, 'Theia IDE');
  const root = path.join(process.env.RENTGEN_EDITOR_PROFILE, 'workspace');
  const end = Date.now() + 2500;
  while (!workspace.workspaceFolders?.length && Date.now() < end)
    await new Promise(resolve => setTimeout(resolve, 20));
  assert.equal(workspace.isTrusted, true);
  assert.equal(workspace.workspaceFolders?.length, 1);
  assert.equal(path.resolve(workspace.workspaceFolders[0].uri.fsPath).toLowerCase(), root.toLowerCase());
  const late = mode === 'visible-late-edit';
  const switching = late || mode === 'visible-switch';
  state.stage = 'open-file';
  const open = name => workspace.openTextDocument(vscode.Uri.file(path.join(root, name)));
  const first = late ? undefined : await open('peer-navigation.bsl');
  // Written and explicitly saved by nav-peer in this same workspace.
  if (!late) assert.equal(first.getText(), '// unsaved peer selection');
  const input = switching ? await open('visible-switch.bsl') : undefined;
  const original = '// before switch', edited = '// unsaved switch';
  if (switching) {
    assert.equal(input.getText(), original);
    assert.equal(workspace.getConfiguration('files', input.uri).get('autoSave'), 'off');
  }
  state.stage = 'show-file';
  // In the late trial only the model is prepared. No widget may be visible
  // until the delayed action triggered by the verified source open event.
  const empty = () => win.state.focused && !win.activeTextEditor && !win.visibleTextEditors.length &&
    win.tabGroups?.all?.every(group => group.tabs.length === 0);
  const file = late ? undefined : await show(first);
  assert.ok(!workspace.textDocuments.some(source));
  if (late) assert.ok(empty());
  state[late ? 'empty_ms' : 'visible_ms'] = elapsed();
  let target, current, edit, opened;
  const sinceOpen = () => Number((process.hrtime.bigint() - opened) / 1000n);
  const observe = editor => {
    if (late ? !state.trigger_us && editor : !target && editor !== file) state.layout_changed = true;
    if (target && editor && editor !== file && editor.document !== (switching ? input : target))
      state.layout_changed = true;
    if (source(editor?.document)) state.source_shown = true;
    if (current && editor !== current) state.lost_focus = true;
    if (!current && editor && (switching ? editor.document === input : editor.document === target))
      current = editor;
  };
  const range = switching ? new vscode.Range(input.positionAt(0), input.positionAt(original.length)) : undefined;
  const writeEdit = async editor => {
    assert.ok(!state.layout_changed && !state.lost_focus && active(editor));
    current ??= editor;
    assert.equal(current, editor);
    state.switched_ms = elapsed();
    if (late) state.switched_us = sinceOpen();
    state.stage = 'edit';
    assert.equal(await editor.edit(change => change.replace(range, edited)), true);
    assert.ok(input.isDirty && input.getText() === edited && active(editor));
    state.edited_ms = elapsed();
    if (late) {
      state.edited_us = sinceOpen();
      editor.selection = new vscode.Selection(0, edited.length, 0, 0);
    }
  };
  const switchAndEdit = async () => {
    if (late) {
      // Keep the window empty for the full first interval. Account for the
      // time already spent hashing the opened source and recheck early ticks.
      for (let remaining; (remaining = 1100001 - sinceOpen()) > 0; )
        await new Promise(resolve => setTimeout(resolve, Math.ceil(remaining / 1000)));
      state.trigger_us = sinceOpen();
      assert.ok(state.trigger_us > 1100000 && state.trigger_us < 1300000 && empty() && !state.source_shown);
      state.empty_until_trigger = true;
    }
    state.stage = 'switch';
    assert.ok(!state.layout_changed && !state.lost_focus);
    if (late) await showAndEdit(win, input, writeEdit);
    else await writeEdit(await show(input, file));
  };
  state.stage = 'events';
  if (late) {
    const changed = () => { if (!state.trigger_us && !empty()) state.layout_changed = true; };
    context.subscriptions.push(win.tabGroups.onDidChangeTabs(changed), win.tabGroups.onDidChangeTabGroups(changed));
  }
  context.subscriptions.push(
    win.onDidChangeWindowState(event => {if (!event.focused) state.lost_focus = true;}),
    win.onDidChangeActiveTextEditor(observe),
    win.onDidChangeVisibleTextEditors(editors => {
      if (late ? !state.trigger_us && editors.length : !target) state.layout_changed = true;
      if (editors.some(editor => source(editor.document))) state.source_shown = true;
    }),
    workspace.onDidChangeTextDocument(event => {
      if (event.document === first && event.contentChanges.length) state.layout_changed = true;
    }),
    workspace.onDidOpenTextDocument(doc => {
      if (!source(doc)) return;
      if (target || (late ? !empty() : !active(file) || first.isDirty)) state.layout_changed = true;
      if (target) return;
      target = doc;
      opened = process.hrtime.bigint();
      state.stage = 'opened';
      state.opened_ms = elapsed();
      state.source_sha256 = createHash('sha256').update(doc.getText()).digest('hex');
      // Trigger from the real provider event. No estimate of Core latency.
      if (switching) edit = switchAndEdit().catch(() => {state.edit_failed = true;});
    })
  );
  state.stage = 'watching';
  async function observeResult() {
    assert.ok(target);
    if (switching) {
      await edit;
      assert.ok(!state.edit_failed && input.isDirty && input.getText() === edited);
      assert.equal(await fs.readFile(input.uri.fsPath, 'utf8'), original);
      state.disk_unchanged = true;
      assert.equal(current?.document, input);
      if (late) {
        const {anchor, active} = current.selection;
        assert.ok(current.selections.length === 1 && anchor.line === 0 && anchor.character === edited.length &&
          active.line === 0 && active.character === 0);
        state.reversed_selection_retained = true;
      }
    } else {
      assert.equal(current?.document, target);
      assert.ok(!target.isDirty);
    }
    assert.ok(active(current));
    if (win.visibleTextEditors.some(editor => source(editor.document))) state.source_shown = true;
    return {...state};
  }
  return observeResult;
}
