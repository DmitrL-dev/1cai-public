'use strict';

// This probe only observes the public host API. Times start at compare.cjs
// entry, which can be later than Companion activation. No synthetic events,
// polling, provider interception or calls that change the editor.
function observePublication(vscode, start) {
  const win = vscode.window, workspace = vscode.workspace;
  const events = [], subscriptions = {}, listeners = [];
  const trace = {schema:1, subscriptions, truncated:false, events, source_events:null};
  // Relate callbacks to the exact model verified by the independent read.
  // Another rentgen-view (e.g. a draft) is not evidence of source delivery.
  const seen = new WeakMap();
  let signals = 0, finished = false;
  const read = f => {try { return f(); } catch { return null; }};
  const flag = value => typeof value === 'boolean' ? value : null;
  const category = uri => {
    const scheme = read(() => uri?.scheme);
    if (typeof scheme !== 'string') return null;
    return scheme === 'file' || scheme === 'rentgen-view' ? scheme : 'other';
  };
  const kindOf = doc => category(read(() => doc?.uri));
  function tabCount() {
    const all = win.tabGroups?.all;
    if (!Array.isArray(all)) return null;
    let count = 0;
    for (const group of all) {
      if (!Array.isArray(group.tabs)) return null;
      count += group.tabs.length;
    }
    return count;
  }
  function activeTab() {
    const group = win.tabGroups?.activeTabGroup;
    if (!group || !('activeTab' in group)) return null;
    const tab = group.activeTab;
    return !tab ? 'none' : category(tab.input?.uri) ?? 'other';
  }
  function remember(doc, kind, index) {
    if (!seen.has(doc)) seen.set(doc, {opened:null, active:null, visible:null});
    seen.get(doc)[kind] ??= index;
  }
  function capture(kind, event, us = Number((process.hrtime.bigint() - start) / 1000n)) {
    const editor = kind === 'active' ? event :
      read(() => 'activeTextEditor' in win ? win.activeTextEditor : null);
    const doc = read(() => editor?.document);
    const editors = kind === 'visible' ? event : read(() => win.visibleTextEditors);
    const visible = Array.isArray(editors) ? editors.length : null;
    const subject = kind === 'opened' || kind === 'closed' ? event :
      kind === 'edit' ? read(() => event.document) :
      kind === 'input' ? read(() => event.textEditor?.document) : null;
    const index = events.length;
    const model = kindOf(subject), active = editor === undefined ? 'none' : kindOf(doc);
    if (kind === 'opened' && model === 'rentgen-view') remember(subject, kind, index);
    if (kind === 'active' && active === 'rentgen-view') remember(doc, kind, index);
    // A getter can fail for a closing editor. Inspect each handle once, so
    // the recorded flag and the model index refer to the same observation.
    let view_visible = visible === null ? null : false;
    if (visible !== null) {
      for (const item of editors) {
        const same = item && item === editor;
        const current = same ? doc : read(() => item.document);
        const type = same ? active : kindOf(current);
        if (type === 'rentgen-view') {
          view_visible = true;
          if (kind === 'visible') remember(current, kind, index);
        } else if (type === null && !view_visible) view_visible = null;
      }
    }
    events.push({
      us, kind, model, active, dirty:flag(read(() => doc?.isDirty)), visible, view_visible,
      tabs:read(tabCount), tab:read(activeTab),
      focused:flag(read(() => (kind === 'focus' ? event : win.state)?.focused))
    });
    return doc;
  }
  function watch(kind, target, method, include = () => true) {
    subscriptions[kind] = false;
    const listener = read(() => target?.[method]?.(event => {
      if (finished || !subscriptions[kind] || !read(() => include(event))) return;
      // Reserve four entries for entry, activation, readiness and the end.
      if (signals >= 60) {trace.truncated = true; return;}
      signals++;
      capture(kind, event);
    }));
    if (typeof listener?.dispose === 'function') {
      subscriptions[kind] = true;
      listeners.push(listener);
    }
  }
  capture('entry');
  watch('active', win, 'onDidChangeActiveTextEditor');
  watch('visible', win, 'onDidChangeVisibleTextEditors');
  watch('focus', win, 'onDidChangeWindowState');
  const groups = read(() => win.tabGroups);
  watch('tabs', groups, 'onDidChangeTabs');
  watch('groups', groups, 'onDidChangeTabGroups');
  watch('opened', workspace, 'onDidOpenTextDocument');
  watch('closed', workspace, 'onDidCloseTextDocument');
  watch('edit', workspace, 'onDidChangeTextDocument', e => e.contentChanges.length > 0);
  const keyboard = read(() => vscode.TextEditorSelectionChangeKind?.Keyboard);
  const mouse = read(() => vscode.TextEditorSelectionChangeKind?.Mouse);
  watch('input', keyboard != null && mouse != null ? win : null,
    'onDidChangeTextEditorSelection', e => e.kind === keyboard || e.kind === mouse);
  return {
    activated() {capture('activated');},
    ready(us) {capture('ready', undefined, us);},
    finish(kind, verified) {
      if (!finished) {
        finished = true;
        const current = capture(kind);
        if (verified && current && current !== verified) {
          // The URI may survive a model replacement. Keep a failed trace
          // for diagnosis, without attributing events to the replacement.
          events.at(-1).kind = 'failed';
        } else if (verified) {
          trace.source_events = seen.get(verified) ?? {opened:null, active:null, visible:null};
        }
        for (const listener of listeners) read(() => listener.dispose());
      }
      return trace;
    }
  };
}

module.exports = {observePublication};
