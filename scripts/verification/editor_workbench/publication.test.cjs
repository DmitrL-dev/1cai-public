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
