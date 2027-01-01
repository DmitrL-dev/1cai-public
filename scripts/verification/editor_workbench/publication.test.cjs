'use strict';

// Exercise the event recorder in isolation. Installed editor acceptance and
// the real order of notifications are checked in the Windows window trial.
const test = require('node:test');
const assert = require('node:assert/strict');
const {observePublication} = require('./publication.cjs');

function signal() {
  const listeners = new Set();
  return {
    subscribe(fn) {
      listeners.add(fn);
      return {dispose:() => listeners.delete(fn)};
    },
    emit(value) { for (const listener of listeners) listener(value); },
    count() { return listeners.size; }
  };
}

function observe(window, workspace = {}) {
  const start = process.hrtime.bigint();
  const probe = observePublication({window, workspace,
    TextEditorSelectionChangeKind:{Keyboard:1, Mouse:2}}, start);
  return {probe, ready() {
    probe.activated();
    probe.ready(Number((process.hrtime.bigint()-start)/1000n));
  }};
}

test('only the verified model identifies source events, even with an identical URI', () => {
  const [opened, active, visible, edit, input, focus, tabs, groups, closed] =
    Array.from({length:9}, signal);
  const uri = {scheme:'rentgen-view', path:'private-path', authority:'private-token'};
  const doc = {uri, isDirty:false, getText() {throw new Error('should never read text');}};
  const editor = {document:doc};
  const tab = {input:{uri}, label:'private-tab'};
  const win = {
    activeTextEditor:undefined, visibleTextEditors:[], state:{focused:true},
    onDidChangeActiveTextEditor:active.subscribe, onDidChangeVisibleTextEditors:visible.subscribe,
    onDidChangeWindowState:focus.subscribe, onDidChangeTextEditorSelection:input.subscribe,
    tabGroups:{all:[{tabs:[tab]}], activeTabGroup:{activeTab:tab},
      onDidChangeTabs:tabs.subscribe, onDidChangeTabGroups:groups.subscribe}
  };
  const {probe,ready} = observe(win, {onDidOpenTextDocument:opened.subscribe,
    onDidCloseTextDocument:closed.subscribe, onDidChangeTextDocument:edit.subscribe});
  const prior = {...doc};
  opened.emit(prior);
  closed.emit(prior);
  opened.emit(doc);
  tabs.emit({opened:[tab]});
  groups.emit({private:true});
  visible.emit(win.visibleTextEditors = [editor]);
  active.emit(win.activeTextEditor = editor);
  active.emit(editor);
  focus.emit({focused:false});
  edit.emit({document:doc, contentChanges:[]});
  edit.emit({document:doc, contentChanges:[{text:'private-text'}]});
  input.emit({kind:3,textEditor:editor});
  input.emit({kind:1,textEditor:editor});
  ready();
  const trace = probe.finish('verified',doc);
  assert.deepEqual(trace.source_events, {opened:3,visible:6,active:7});
  assert.deepEqual(trace.events.map(e => e.kind), ['entry','opened','closed','opened',
    'tabs','groups','visible','active','active','focus','edit','input','activated','ready','verified']);
  assert.equal(trace.events[0].active,'none');
  assert.equal(trace.events[0].visible,0);
  assert.equal(trace.events[6].view_visible,true);
  assert.equal(trace.events[9].focused,false);
  assert.equal(trace.events[9].tabs,1);
  assert.ok(trace.events.every((event, i) => !i || event.us >= trace.events[i-1].us));
  assert.ok(Object.values(trace.subscriptions).every(Boolean));
  assert.doesNotMatch(JSON.stringify(trace), /private|path|authority|pid|label|text|uri/i);
  for (const source of [opened,active,visible,edit,input,focus,tabs,groups,closed])
    assert.equal(source.count(),0);
  assert.equal(probe.finish('failed'),trace);
  assert.equal(trace.events.at(-1).kind,'verified');
});

test('missing or throwing APIs leave unavailable signals and unobserved times explicit', () => {
  const doc = {uri:{scheme:'rentgen-view'}, isDirty:false};
  const {probe,ready} = observe({
    activeTextEditor:{document:doc},
    get tabGroups() {throw new Error('private');},
    get visibleTextEditors() {throw new Error('private');},
    onDidChangeActiveTextEditor() {throw new Error('private');}
  });
  ready();
  const trace = probe.finish('verified',doc);
  assert.ok(Object.values(trace.subscriptions).every(value => value === false));
  assert.deepEqual(trace.source_events, {opened:null,active:null,visible:null});
  for (const row of trace.events) {
    assert.equal(row.active,'rentgen-view');
    for (const key of ['tab','tabs','visible','view_visible','focused']) assert.equal(row[key],null);
  }
  assert.ok(!JSON.stringify(trace).includes('private'));
});

test('a late tab snapshot does not backfill a missing event subscription', () => {
  const win = {};
  const {probe,ready} = observe(win);
  win.tabGroups = {all:[{tabs:[]}]};
  ready();
  const trace = probe.finish('recovered');
  assert.equal(trace.subscriptions.tabs,false);
  assert.equal(trace.events[0].tabs,null);
  assert.equal(trace.events[1].tabs,0);
  assert.equal(trace.source_events,null);
});

test('late open, empty callbacks and partially unavailable editors keep exact source indices', () => {
  const [visible, active, opened] = [signal(), signal(), signal()];
  const doc = {uri:{scheme:'rentgen-view'},isDirty:false}, editor = {document:doc};
  const closing = {get document() {throw new Error('private');}};
  const win = {onDidChangeVisibleTextEditors:visible.subscribe,
    onDidChangeActiveTextEditor:active.subscribe};
  const {probe,ready} = observe(win,{onDidOpenTextDocument:opened.subscribe});
  active.emit(undefined);
  visible.emit([]);
  visible.emit([closing]);
  active.emit(win.activeTextEditor = editor);
  visible.emit([closing,editor]);
  opened.emit(doc);
  ready();
  const {events,source_events} = probe.finish('verified',doc);
  assert.equal(events[1].active,'none');
  assert.deepEqual(events.slice(2,4).map(e => e.view_visible),[false,null]);
  assert.equal(events[5].view_visible,true);
  assert.deepEqual(source_events,{active:4,visible:5,opened:6});
});

test('a changed document getter cannot attach a previous notification to its replacement', () => {
  const visible = signal();
  const first = {uri:{scheme:'rentgen-view'}}, replacement = {...first};
  const win = {onDidChangeVisibleTextEditors:visible.subscribe};
  const {probe,ready} = observe(win);
  let reads = 0;
  win.activeTextEditor = {get document() {return reads++ ? replacement : first;}};
  visible.emit([win.activeTextEditor]);
  win.activeTextEditor = {document:replacement};
  ready();
  const trace = probe.finish('verified',replacement);
  assert.equal(reads,1);
  assert.equal(trace.events[1].view_visible,true);
  assert.equal(trace.source_events.visible,null);
});

test('a different active model at confirmation leaves a failed trace, even for the same URI', () => {
  const opened = signal(), doc = {uri:{scheme:'rentgen-view'}};
  const win = {activeTextEditor:{document:doc}};
  const {probe,ready} = observe(win,{onDidOpenTextDocument:opened.subscribe});
  opened.emit(doc);
  ready();
  win.activeTextEditor = {document:{...doc}};
  const trace = probe.finish('verified',doc);
  assert.equal(trace.events.at(-1).kind,'failed');
  assert.equal(trace.source_events,null);
  assert.equal(opened.count(),0);
});

test('notification storms cannot hide readiness, failure or listener cleanup', () => {
  const focus = signal();
  const {probe,ready} = observe({onDidChangeWindowState:focus.subscribe});
  for (let i=0;i<1000;i++) focus.emit({focused:i%2===0});
  ready();
  const trace = probe.finish('failed');
  assert.equal(trace.truncated,true);
  assert.equal(trace.events.length,64);
  assert.equal(trace.source_events,null);
  assert.deepEqual(trace.events.slice(-3).map(e => e.kind),['activated','ready','failed']);
  assert.equal(focus.count(),0);
});

// These checks control callback order only. The Windows probe still needs
// two independent clocks and a real dirty file for the timed observation.
const {showAndEdit} = require('./visible/late-action.cjs');

function lateFixture() {
  const active = signal(), visible = signal();
  const input = {isDirty:false,isClosed:false};
  const editor = {document:input};
  const calls = [];
  const win = {
    state:{focused:true}, activeTextEditor:undefined, visibleTextEditors:[],
    onDidChangeActiveTextEditor:active.subscribe,
    onDidChangeVisibleTextEditors:visible.subscribe
  };
  const publish = part => {
    if (part === 'active') {
      win.activeTextEditor = editor;
      active.emit(editor);
    } else {
      win.visibleTextEditors = [editor];
      visible.emit([editor]);
    }
  };
  const write = current => {
    assert.equal(current,editor);
    calls.push('write');
    input.isDirty = true;
  };
  const clean = () => assert.equal(active.count()+visible.count(),0);
  return {win,input,editor,calls,publish,write,clean};
}

for (const first of ['active','visible']) {
  test('late edit waits for both signals and starts before show returns, first '+first, async () => {
    const {win,input,editor,calls,publish,write,clean} = lateFixture();
    win.showTextDocument = async (doc,options) => {
      assert.equal(doc,input);
      assert.deepEqual(options,{preview:false});
      publish(first);
      await Promise.resolve();
      assert.deepEqual(calls,[]);
      publish(first === 'active' ? 'visible' : 'active');
      await Promise.resolve();
      assert.deepEqual(calls,['write']);
      publish(first);
      calls.push('shown');
      return editor;
    };
    await showAndEdit(win,input,write);
    clean();
    assert.deepEqual(calls,['write','shown']);
  });
}

test('a Theia show rejection still requires both signals for the same file', async () => {
  const {win,input,calls,publish,write,clean} = lateFixture();
  win.showTextDocument = () => {
    setImmediate(() => {publish('active');publish('visible');});
    throw new Error('Failed to show text document (test)');
  };
  await showAndEdit(win,input,write);
  clean();
  assert.deepEqual(calls,['write']);
});

for (const fault of ['focus','different','closed','dirty','error','timeout']) {
  test('late edit refuses '+fault+' and ignores callbacks after failure', async () => {
    const {win,input,editor,calls,publish,write,clean} = lateFixture();
    win.showTextDocument = () => {
      if (fault === 'error') throw new Error('Failed to load extension');
      if (fault === 'timeout') return editor;
      if (fault === 'focus') win.state.focused = false;
      if (fault === 'different') editor.document = {};
      if (fault === 'closed') input.isClosed = true;
      if (fault === 'dirty') input.isDirty = true;
      publish('visible');
      publish('active');
      return editor;
    };
    await assert.rejects(showAndEdit(win,input,write,100),
      fault === 'timeout' ? /VISIBLE_EDITOR_TIMEOUT/ : fault === 'error' ? /Failed to load extension/ : {code:'ERR_ASSERTION'});
    clean();
    publish('active');
    publish('visible');
    await Promise.resolve();
    assert.deepEqual(calls,[]);
  });
}

test('an early edit cannot conceal a mismatched show result or a failed write', async () => {
  for (const failure of ['editor','write']) {
    const {win,input,editor,calls,publish,write,clean} = lateFixture();
    win.showTextDocument = async () => {
      publish('active');
      publish('visible');
      await Promise.resolve();
      return failure === 'editor' ? {document:{}} : editor;
    };
    await assert.rejects(showAndEdit(win,input,current => {
      write(current);
      if (failure === 'write') throw new Error('WRITE_REFUSED');
    }), failure === 'write' ? /WRITE_REFUSED/ : {code:'ERR_ASSERTION'});
    clean();
    assert.deepEqual(calls,['write']);
  }
});
