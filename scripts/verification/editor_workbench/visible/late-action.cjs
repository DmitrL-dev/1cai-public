'use strict';
// Only for the initially empty Theia window. The editor can become usable
// before showTextDocument resolves. Both observations must still succeed.
const assert = require('node:assert/strict');

async function showAndEdit(win, input, edit, timeout = 2500) {
  assert.ok(win.state.focused && !win.activeTextEditor && !win.visibleTextEditors.length);
  assert.ok(!input.isClosed && !input.isDirty);
  const subscriptions = [];
  let timer, finished = false, selected, check;
  const ready = new Promise((resolve, reject) => {
    check = () => {
      if (finished || selected) return;
      try {
        const editor = win.activeTextEditor;
        assert.ok(win.state.focused && !input.isClosed && !input.isDirty);
        assert.ok(!editor || editor.document === input);
        assert.ok(win.visibleTextEditors.every(item => item.document === input));
        if (editor && win.visibleTextEditors.includes(editor)) {
          selected = editor;
          resolve(editor);
        }
      } catch (error) { reject(error); }
    };
  });
  try {
    subscriptions.push(win.onDidChangeActiveTextEditor(check));
    subscriptions.push(win.onDidChangeVisibleTextEditors(check));
    const written = ready.then(editor => {
      assert.ok(!finished && win.state.focused && win.activeTextEditor === editor);
      assert.ok(win.visibleTextEditors.includes(editor) && editor.document === input);
      assert.ok(!input.isClosed && !input.isDirty);
      return edit(editor);
    });
    const shown = Promise.resolve().then(() => win.showTextDocument(input, {preview:false}))
      .then(editor => {
        assert.equal(editor?.document, input);
        check();
      }, error => {
        // Theia can publish this editor after this specific rejection.
        if (!error?.message?.startsWith('Failed to show text document ')) throw error;
        check();
      });
    await Promise.race([
      Promise.all([shown, written]),
      new Promise((_, reject) => {timer = setTimeout(() => reject(new Error('VISIBLE_EDITOR_TIMEOUT')), timeout);})
    ]);
    assert.ok(win.state.focused && win.activeTextEditor === selected && win.visibleTextEditors.includes(selected));
  } finally {
    finished = true;
    clearTimeout(timer);
    for (const subscription of subscriptions) subscription.dispose();
  }
}

module.exports = {showAndEdit};
