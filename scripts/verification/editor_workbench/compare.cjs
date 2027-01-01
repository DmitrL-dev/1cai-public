'use strict';
// An isolated Extension Host trial. Both editors receive identical test code.
// This does not run in the product, modify the VSIX, or simulate a VS Code API.
const vscode = require('vscode');
const fs = require('node:fs/promises');
const path = require('node:path');
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const {failure} = require('./phase.cjs');

// Record categories only. Never copy a URI, title or text.
function focusSnapshot(attempt) {
  const win=vscode.window, doc=win.activeTextEditor?.document;
  const kind=uri=>!uri?'none':['file','output','untitled','rentgen-view'].includes(uri.scheme)?uri.scheme:'other';
  let tab=null;
  try {
    const group=win.tabGroups?.activeTabGroup;
    if (group && 'activeTab' in group) tab=kind(group.activeTab?.input?.uri);
  } catch { /* Preserve the original failure when tab groups are unsupported. */ }
  return {active:kind(doc?.uri),tab,
    layout_ms:attempt?.layout_ms,overlap_ms:attempt?.overlap_ms,
    activity:attempt?.activity,had_editor:attempt?.had_editor,
    same_editor:attempt?.same_editor,acknowledged:attempt?.acknowledged,
    focused:win.state?.focused,dirty:doc?.isDirty,visible:win.visibleTextEditors?.some(
      x=>x.document?.uri?.scheme==='rentgen-view')};
}

// Only bounded primitive observations may enter the private host result.
// The native receipt verifier replays the decisions with this job's Rust code.
function layoutTrace(focus) {
  const trace=focus.layout_trace;
  const exact=(value,keys)=>assert.deepEqual(Object.keys(value).sort(),keys.sort());
  const flags=(value,keys)=>keys.forEach(key=>assert.equal(typeof value[key],'boolean'));
  const count=n=>n===null || (Number.isSafeInteger(n) && n>=0 && n<=65535);
  exact(trace,['read','rounds']);
  const {read,rounds}=trace;
  const readKeys=['initial','theia','focused_before','focused_after','visible_editor','changed','interrupted'];
  exact(read,[...readKeys,'read_us']);
  flags(read,readKeys);
  assert.equal(read.read_us,focus.initial_read_us);
  assert.ok(Array.isArray(rounds) && rounds.length>=2 && rounds.length<=9);
  let total=0;
  for (const [i,step] of rounds.entries()) {
    exact(step,['frame','wait_ms','visible','tabs']);
    const keys=['initial','theia','empty','changed','focused','interrupted'];
    exact(step.frame,[...keys,'round']);
    flags(step.frame,keys);
    assert.equal(step.frame.round,i);
    assert.ok(count(step.visible) && count(step.tabs));
    assert.ok(Number.isSafeInteger(step.wait_ms) && step.wait_ms>=0 && step.wait_ms<=2500);
    total+=step.wait_ms;
  }
  assert.equal(total,focus.layout_ms);
  return trace;
}

// Never show the editor again. Displacement after confirmation invalidates the run.
function observePeer(doc) {
  let timer,listener,confirmed=false,lost=false;
  const current=()=>vscode.window.activeTextEditor?.document===doc && !doc.isClosed;
  const ready=new Promise((resolve,reject)=>{
    const inspect=(editor,mode)=>{
      if (confirmed) {
        if (editor?.document!==doc || !current()) lost=true;
      } else if (editor?.document===doc && current()) {
        confirmed=true;
        clearTimeout(timer);
        resolve(mode);
      }
    };
    timer=setTimeout(()=>reject(new Error('PEER_FOCUS_TIMEOUT')),2500);
    listener=vscode.window.onDidChangeActiveTextEditor(editor=>inspect(editor,'event'));
    inspect(vscode.window.activeTextEditor,'direct');
  });
  return {ready,current:()=>confirmed && !lost && current(),
    dispose:()=>{clearTimeout(timer);listener?.dispose();}};
}

// Verify the editor-side breakpoint lifecycle on a real local BSL document.
// No debug adapter or simulated debug session is started.
function breakpointProbe(uri) {
  const point = new vscode.SourceBreakpoint(new vscode.Location(uri, new vscode.Position(1,0)));
  const present = () => vscode.debug.breakpoints.some(p =>
    p.location?.uri.toString() === uri.toString() && p.location.range.start.line === 1);
  assert.ok(!present());
  try {
    vscode.debug.addBreakpoints([point]);
    assert.ok(present());
  } finally {
    vscode.debug.removeBreakpoints([point]);
  }
  assert.ok(!present());
}

exports.run = async ({moduleRow,replace,problems}) => {
  const phase = process.env.RENTGEN_SHELL_TRIAL;
  const root = process.env.RENTGEN_EDITOR_PROFILE;
  const read = async name => JSON.parse(await fs.readFile(path.join(root,name+'.json'),'utf8'));
  const write = async (name,value) => fs.writeFile(path.join(root,name+'.json'),JSON.stringify(value),{flag:'wx'});
  const report = {phase,passed:false,checkpoint:'environment',pid:process.pid,api:vscode.version,
    activation_ms:Date.now()-Number(process.env.RENTGEN_START_MS)};
  const probeStart=process.hrtime.bigint();
  let peer, visible, publication;
  const mark = async (name,run) => {
    report.checkpoint = name;
    const start = process.hrtime.bigint();
    try { return await run(); }
    finally { report[name+'_us'] = Number((process.hrtime.bigint()-start)/1000n); }
  };
  try {
    const paired=/^(?:reload|visible)-(?:[0-9]|1[01])$/.test(phase);
    const switching=phase==='visible-switch' || phase==='visible-late-edit';
    const reopening=phase==='nav-reopen' || paired;
    if (reopening || switching)
      publication=require('./publication.cjs').observePublication(vscode,probeStart);
    const scenario = await read('scenario');
    report.breakpoints = 'untested';
    const commands = await vscode.commands.getCommands();
    report.accessibility_commands = commands.filter(id=>/accessibilityHelp|accessibleView/i.test(id)).length;
    report.problems_command = commands.includes('workbench.actions.view.problems');
    report.checkpoint = 'workspace';
    for (let i=0;i<100 && !vscode.workspace.workspaceFolders?.length;i++) {
      await new Promise(resolve=>setTimeout(resolve,100));
    }
    report.trusted = vscode.workspace.isTrusted;
    assert.equal(report.trusted,true);
    assert.equal(vscode.workspace.workspaceFolders?.length,1);
    assert.equal(path.resolve(vscode.workspace.workspaceFolders[0].uri.fsPath).toLowerCase(),
      path.resolve(scenario.workspace).toLowerCase());
    report.checkpoint = 'extension';
    const ext = vscode.extensions.getExtension('rentgen.project-companion');
    const trial = await read(paired || switching ? phase : 'trial');
    assert.equal(ext?.packageJSON?.version, trial.version);
    if (paired || switching) {
      assert.ok(trial.side==='after' || (paired && trial.side==='before'));
      const hashes=[];
      for (const name of ['extension.cjs','lib/views.cjs','lib/rust-index.cjs','lib/owned-review.cjs','lib/metadata-view.cjs','lib/revision-ui.cjs','lib/edit-ui.cjs','lib/semantic-view.cjs']) {
        const bytes=await fs.readFile(path.join(ext.extensionPath,name));
        hashes.push(createHash('sha256').update(bytes).digest('hex'));
      }
      assert.deepEqual(hashes,trial.entry_hashes);
      report.entry_hashes=hashes;
      report.source_sha256=scenario.original_sha256;
    }
    const api = await mark('activate',()=>ext.activate());
    publication?.activated();
    if (phase.startsWith('visible-')) {
      report.checkpoint='visible-start';
      assert.ok(trial.durable && trial.shell==='theia');
      const witness=vscode.extensions.getExtension('rentgen-verification.visible-start');
      assert.ok(witness?.isActive);
      visible=witness.exports;
      assert.equal(typeof visible?.observeResult,'function');
    }
    if (switching) {
      report.checkpoint='visible-interruption';
      assert.equal(trial.side,'after');
      assert.equal(api.projectId,scenario.snapshot.project_id);
      assert.equal(api.navigationStorage,'durable-v1');
      const {entry_ms,marks_us}=api.activationClock;
      report.companion_clock={entry_ms:entry_ms-Number(process.env.RENTGEN_START_MS),marks_us};
      // Drain the late action even if the source was shown too early.
      if (phase==='visible-late-edit') report.visible=await visible.observeResult();
      // An interruption can defer the initial show before it starts, or
      // abort it during the layout wait. Neither qualifies as an open.
      assert.equal(api.sourceRestoreStatus(),undefined);
      assert.equal(api.sourceRestoreAttempt(),undefined);
      const selected={snapshot:scenario.snapshot,query:'',selection:{kind:'source',ref:scenario.ref}};
      if (api.ready) {
        assert.deepEqual(api.workbenchSnapshot(),selected);
        report.interruption='deferred';
      } else {
        assert.ok(['WORKBENCH_FOCUS_ELSEWHERE','WORKBENCH_SHOW_UNCONFIRMED'].includes(api.error));
        assert.equal(api.selectedSnapshot(),null);
        report.interruption=api.error;
      }
      report.checkpoint='visible-unsaved';
      report.visible ??= await visible.observeResult();
      report.dirty_before_reload=true;
      await mark('reload',()=>vscode.commands.executeCommand('rentgen.reloadWorkbench'));
      report.checkpoint='visible-recovered';
      assert.equal(api.ready,true);
      assert.equal(api.sourceRestoreStatus(),undefined);
      assert.deepEqual(api.workbenchSnapshot(),selected);
      report.visible=await visible.observeResult();
      report.dirty_retained=true;
      report.selection_restored=true;
    }
    report.checkpoint = 'profile';
    if (!api?.ready) {
      if (reopening) {
        report.focus=focusSnapshot(api?.sourceRestoreAttempt?.());
      }
      report.reason = ['TRUST_REQUIRED','EDITOR_PROFILE_REQUIRED','WINDOWS_PROFILE_REQUIRED','UNKNOWN_VIEW_HANDLE',
        'WORKBENCH_OPEN_UNCONFIRMED','WORKBENCH_SHOW_UNCONFIRMED','WORKBENCH_STATE_INVALID',
        'WORKBENCH_MODEL_CHANGED','WORKBENCH_FOCUS_ELSEWHERE','WORKBENCH_NOT_VISIBLE',
        'WORKBENCH_FOCUS_UNCONFIRMED','WORKBENCH_FOCUS_UNAVAILABLE',
        'WORKBENCH_STATE_CONFLICT','WORKBENCH_PROFILE_MISMATCH','PROJECT_FORBIDDEN','CLI_TIMEOUT',
        'CLI_FAILED','SOURCE_REF_MISMATCH','SNAPSHOT_CORRUPT','INVALID_CORE_RESPONSE','CONTENT_HASH_MISMATCH'].includes(api?.error)
        ? api.error : !api ? 'NO_API' : api.projectId ? 'RESTORE_FAILED' : 'NOT_READY';
      throw new Error('NOT_READY');
    }
    report.checkpoint = 'profile-project';
    assert.equal(api.projectId, scenario.snapshot.project_id);
    report.checkpoint = 'profile-storage';
    assert.equal(api.navigationStorage,trial.durable?'durable-v1':'workspaceState');
    report.navigation_storage=api.navigationStorage;
    report.checkpoint = 'profile-snapshot';
    assert.deepEqual(api.selectedSnapshot(),scenario.snapshot);
    report.ready_ms = Date.now()-Number(process.env.RENTGEN_START_MS);
    report.probe_ready_us = Number((process.hrtime.bigint()-probeStart)/1000n);
    publication?.ready(report.probe_ready_us);
    if (switching) {
      // Recovery has a separate receipt. Never count it as a paired startup.
      report.recovered=true;
      report.editor_publication=publication.finish('recovered');
    } else if (phase.startsWith('nav-') || paired) {
      assert.equal(trial.durable,true);
      const prior = await read('expected');
      const restored = {kind:'source',ref:scenario.ref};
      const signal = id => fs.mkdir(path.join(root,id));
      const waitFor = async id => {
        const end = Date.now()+65000;
        while (Date.now()<end) {
          try {
            assert.ok((await fs.lstat(path.join(root,id))).isDirectory());
            return;
          } catch (error) { if (error.code!=='ENOENT') throw error; }
          await new Promise(resolve=>setTimeout(resolve,100));
        }
        throw Object.assign(new Error('EDITOR_BARRIER_TIMEOUT'),{code:'ETIMEDOUT'});
      };
      report.checkpoint='nav-restored';
      assert.deepEqual(api.workbenchSnapshot().selection,reopening?restored:prior.selection);
      if (!reopening) {
        assert.equal(prior.selection.kind,'draft');
        report.draft_restore=api.draftRestoreStatus();
        assert.ok((trial.shell==='theia'?['passive','deferred']:['direct']).includes(report.draft_restore));
      }
      report.selection_restored=true;
      if (phase==='nav-owner') {
        report.checkpoint='nav-wait-peer';
        await waitFor('navigation-ready');
        await mark('change',()=>api.openSourceRef(scenario.ref));
        assert.deepEqual(api.workbenchSnapshot().selection,restored);
        assert.equal(createHash('sha256').update(vscode.window.activeTextEditor.document.getText()).digest('hex'),scenario.original_sha256);
        await signal('navigation-changed');
        report.checkpoint='nav-wait-reload';
        await waitFor('navigation-reloaded');
        report.selection_published=true;
      } else if (phase==='nav-peer') {
        report.checkpoint='nav-unsaved';
        const filename=path.join(scenario.workspace,'peer-navigation.bsl');
        await fs.writeFile(filename,'// original',{flag:'wx'});
        const doc=await vscode.workspace.openTextDocument(vscode.Uri.file(filename));
        const editor=await mark('peer_activation',async()=>{
          const shown=await vscode.window.showTextDocument(doc,{preview:false});
          assert.equal(shown.document,doc);
          peer=observePeer(doc);
          report.peer_activation=await peer.ready;
          return shown;
        });
        report.autosave_off=vscode.workspace.getConfiguration('files',doc.uri).get('autoSave')==='off';
        assert.equal(report.autosave_off,true);
        assert.equal(editor.document.uri.toString(),doc.uri.toString());
        const local='// unsaved peer selection';
        // Exercise typing in the active editor, without going through a
        // workspace-wide edit provider that may save affected resources.
        const span=new vscode.Range(doc.positionAt(0),doc.positionAt(doc.getText().length));
        report.checkpoint='before-edit-focus';
        assert.ok(peer.current() && !doc.isDirty);
        report.focus_before_edit=true;
        assert.equal(await editor.edit(edit=>edit.replace(span,local)),true);
        const unchanged=async stage=>{
          report.checkpoint=stage+'-dirty';
          assert.equal(doc.isDirty,true);
          report.checkpoint=stage+'-buffer';
          assert.equal(doc.getText(),local);
          report.checkpoint=stage+'-focus';
          assert.ok(peer.current());
          assert.equal(vscode.window.activeTextEditor?.document.uri.toString(),doc.uri.toString());
          report.checkpoint=stage+'-disk';
          assert.equal(await fs.readFile(filename,'utf8'),'// original');
        };
        await unchanged('typed');
        await signal('navigation-ready');
        report.checkpoint='nav-wait-change';
        await waitFor('navigation-changed');
        await unchanged('published');
        const conflict=/WORKBENCH_STATE_CONFLICT/;
        await mark('stale_save',()=>assert.rejects(api.search('stale'),conflict));
        report.stale_save_refused=true;
        await mark('stale_reset',()=>assert.rejects(vscode.commands.executeCommand('rentgen.resetWorkbench'),conflict));
        report.stale_reset_refused=true;
        await unchanged('before-reload');
        report.dirty_before_reload=true;
        await mark('reload',()=>vscode.commands.executeCommand('rentgen.reloadWorkbench'));
        report.checkpoint='reloaded-selection';
        assert.deepEqual(api.workbenchSnapshot().selection,restored);
        report.checkpoint='reloaded-query';
        assert.equal(api.workbenchSnapshot().query,'');
        report.selection_reloaded=true;
        await unchanged('after-reload');
        assert.ok(peer.current());
        report.focus_retained=true;
        report.dirty_retained=true;
        await signal('navigation-reloaded');
        report.checkpoint='explicit-save';
        assert.equal(await doc.save(),true);
        assert.equal(doc.isDirty,false);
        assert.equal(await fs.readFile(filename,'utf8'),local);
        report.explicit_save_verified=true;
      } else {
        assert.ok(reopening);
        report.checkpoint='nav-source-active';
        const document=vscode.window.activeTextEditor?.document;
        assert.ok(document);
        report.checkpoint='nav-source-clean';
        assert.ok(!document.isClosed && !document.isDirty);
        report.checkpoint='nav-source-scheme';
        if (document.uri.scheme!=='rentgen-view') {
          report.reason=({file:'FOCUS_FILE',untitled:'FOCUS_UNTITLED',output:'FOCUS_OUTPUT'})[document.uri.scheme]??'FOCUS_OTHER';
        }
        assert.equal(document.uri.scheme,'rentgen-view');
        report.checkpoint='nav-source-binding';
        assert.deepEqual(api.revisionBinding(document.uri),{ref:scenario.ref,receipt:null});
        report.checkpoint='nav-source-content';
        assert.equal(createHash('sha256').update(document.getText()).digest('hex'),scenario.original_sha256);
        report.checkpoint='nav-source-query';
        assert.equal(api.workbenchSnapshot().query,'');
        report.checkpoint='nav-focus-observation';
        const focus=api.sourceRestoreStatus();
        assert.ok(['direct','deferred','refocused'].includes(focus.path));
        assert.ok(Number.isSafeInteger(focus.elapsed_us) && focus.elapsed_us>0);
        report.source_activation=focus.path;
        report.source_activation_us=focus.elapsed_us;
        report.source_layout_ms=focus.layout_ms;
        const {entry_ms,marks_us}=api.activationClock;
        const start=Number(process.env.RENTGEN_START_MS);
        assert.ok(Number.isSafeInteger(entry_ms) && entry_ms>=start);
        assert.ok(Array.isArray(marks_us) && marks_us.length===8);
        assert.ok(Number.isSafeInteger(focus.initial_read_us) && focus.initial_read_us>0);
        report.companion_clock={entry_ms:entry_ms-start,marks_us,initial_read_us:focus.initial_read_us};
        const overlap=focus.layout_overlap_ms;
        assert.ok(Number.isSafeInteger(overlap) && overlap>=0 && overlap<=900);
        if (trial.shell!=='theia') assert.equal(overlap,0);
        if (overlap) assert.equal(overlap,Math.min(900,Math.floor(focus.initial_read_us/1000)));
        report.source_overlap_ms=overlap;
        assert.ok(Number.isSafeInteger(focus.layout_ms));
        assert.ok(trial.shell==='theia' ? focus.layout_ms>=1100 && focus.layout_ms<=2500 : focus.layout_ms===0);
        if (visible) {
          assert.equal(focus.layout_ms,1100);
          assert.ok(overlap>0);
        }
        if (phase.startsWith('reload-') && trial.shell==='theia')
          report.source_layout_trace=layoutTrace(focus);
        else assert.ok(!Object.hasOwn(focus,'layout_trace'));
        // Require the same active model across a real fresh Core read.
        // Do not open any document or change selection in this check.
        const checked=await mark('recheck',()=>api.revisionStatus());
        assert.equal(checked.origin,'snapshot');
        assert.equal(checked.editor,'read_only');
        assert.equal(checked.saved_sha256,scenario.original_sha256);
        assert.equal(vscode.window.activeTextEditor?.document,document);
        assert.deepEqual(api.revisionBinding(document.uri),{ref:scenario.ref,receipt:null});
        assert.deepEqual(api.workbenchSnapshot().selection,restored);
        report.source_rechecked=true;
        report.source_verified=true;
        report.editor_publication=publication.finish('verified',document);
        // Keep the user's nonempty selection, including its direction.
        // Record only the outcome, never the selected text or a user position.
        report.checkpoint='nav-source-selection';
        const selected=()=>{
          const editor=vscode.window.activeTextEditor, range=editor?.selection;
          return editor?.document===document && range?.anchor.line===1 && range.anchor.character===10 &&
            range.active.line===1 && range.active.character===15 && document.getText(range)==='Probe';
        };
        vscode.window.activeTextEditor.selection=new vscode.Selection(1,10,1,15);
        const until=Date.now()+2500;
        while (!selected() && Date.now()<until) await new Promise(resolve=>setTimeout(resolve,25));
        assert.ok(selected());
        // Observe the actual public command without retaining old models or
        // closing tabs on the editor's behalf. This comes after the cold checks.
        const models=new WeakSet([document]);
        const sample=()=>{
          const {rss,heapUsed}=process.memoryUsage();
          return {rss,heap:heapUsed,open:vscode.workspace.textDocuments.filter(
            d=>d.uri.scheme==='rentgen-view' && !d.isClosed).length};
        };
        const series={start:sample(),models:1,switches:0,rows:[]};
        const extended=phase==='nav-reopen' && process.env.RENTGEN_LONG_RELOAD==='1';
        const checkpointPeak=async completed=>{
          await signal('sample-'+completed);
          await waitFor('sampled-'+completed);
          assert.ok(selected());
        };
        const listener=vscode.window.onDidChangeActiveTextEditor(editor=>{
          if (editor?.document!==document) series.switches++;
        });
        try {
          if (extended) {
            // Private handshake only. The observation DLL resolves both
            // roles against the supervisor's already-owned Job.
            await write('sample-host',process.pid);
            await checkpointPeak(0);
          }
          for (let i=0;i<(extended?130:6);i++) {
            report.checkpoint='nav-source-reload';
            const start=process.hrtime.bigint();
            await vscode.commands.executeCommand('rentgen.reloadWorkbench');
            const us=Number((process.hrtime.bigint()-start)/1000n);
            const doc=vscode.window.activeTextEditor?.document;
            assert.ok(doc && !doc.isClosed && !doc.isDirty);
            assert.equal(doc,document);
            const status=api.sourceRestoreStatus();
            assert.equal(status?.path,'retained');
            assert.ok(!Object.hasOwn(status,'layout_trace'));
            const direct_read=status.direct===true;
            assert.equal(direct_read,true);
            assert.equal(doc.uri.scheme,'rentgen-view');
            assert.deepEqual(api.revisionBinding(doc.uri),{ref:scenario.ref,receipt:null});
            assert.deepEqual(api.workbenchSnapshot().selection,restored);
            assert.equal(createHash('sha256').update(doc.getText()).digest('hex'),scenario.original_sha256);
            if (!models.has(doc)) { models.add(doc);series.models++; }
            const selection_retained=selected();
            assert.ok(selection_retained);
            series.rows.push({...sample(),us,selection_retained,direct_read});
            // Do not include waiting for the owner of the process tree in
            // command times. Only the requested long run uses these barriers.
            if (extended && [6,38,70,102,130].includes(i+1)) await checkpointPeak(i+1);
          }
        } finally { listener.dispose(); }
        assert.equal(series.models,1);
        assert.equal(series.switches,0);
        assert.ok(series.rows.every(row=>row.open<=series.start.open));
        report.source_reload=series;
        if (visible) {
          report.checkpoint='visible-confirmed';
          report.visible=await visible.observeResult();
        }
      }
    } else if (phase === 'resume') {
      const prior = await read('expected');
      report.checkpoint = 'restore';
      assert.notEqual(process.pid,prior.pid);
      // Observe automatic restoration before independently checking that
      // Core can still return the exact saved bytes. Never select on its behalf.
      const restored = api.workbenchSnapshot().selection;
      const draft = await api.draftDocument(prior.receipt);
      assert.deepEqual(draft.receipt,prior.receipt);
      assert.equal((await vscode.workspace.openTextDocument(draft.uri)).getText(),scenario.edited);
      report.draft_verified = true;
      assert.deepEqual(restored,prior.selection);
      report.selection_restored = true;
    } else {
      assert.equal(phase,'start');
      const item = await mark('search',()=>moduleRow(api,scenario));
      const run = vscode.commands.executeCommand.bind(vscode.commands);
      for (let n=0;n<5;n++) {
        await mark('open'+n,()=>run('rentgen.openSelection',item.token));
        report.checkpoint = 'selection'+n;
        const editor = vscode.window.activeTextEditor;
        assert.equal(editor.selection.active.line,1);
        assert.equal(createHash('sha256').update(editor.document.getText()).digest('hex'),scenario.original_sha256);
      }
      assert.equal(api.workbenchIndexStats().scans,1);
      assert.ok(api.workbenchIndexStats().hits>=4);
      let attachmentText;
      if (!trial.durable) {
        report.checkpoint='attachment-source';
        const ref=scenario.attachment_ref;
        assert.equal(ref.layer_id,'base');
        assert.equal(ref.relative_path,'CommonModules/DeliveryProbe/Ext/Module.bsl');
        assert.deepEqual(ref.snapshot,scenario.snapshot);
        const waitForModel=async ([uri])=>{
          const until=Date.now()+5000;
          while (Date.now()<until) {
            const active=vscode.window.activeTextEditor;
            if (active?.document.uri.toString()===uri.toString()) return active;
            await new Promise(resolve=>setTimeout(resolve,25));
          }
          throw new Error('ATTACHMENT_MODEL');
        };
        const active=await waitForModel(await api.openSourceRef(ref)), doc=active.document;
        assert.equal(doc.uri.scheme,'rentgen-view');
        assert.deepEqual(api.revisionBinding(doc.uri),{ref,receipt:null});
        const verify=()=>{
          assert.equal(vscode.window.activeTextEditor?.document,doc);
          assert.ok(!doc.isClosed && !doc.isDirty);
          assert.equal(createHash('sha256').update(doc.getText().replace(/\r\n/g,'\n')).digest('hex'),ref.raw_sha256);
          assert.deepEqual(api.workbenchSnapshot().selection,{kind:'source',ref});
        };
        verify();
        const waitAt=async (line,character)=>{
          const until=Date.now()+2500;
          while (active.selection.active.line!==line || active.selection.active.character!==character) {
            if (Date.now()>=until) throw new Error('ATTACHMENT_POSITION');
            await new Promise(resolve=>setTimeout(resolve,25));
          }
          verify();
        };
        assert.ok(doc.lineAt(8).text.slice(13).startsWith('РассчитатьСрок('));
        active.selection=new vscode.Selection(8,27,8,19);
        await waitAt(8,19);
        assert.equal(active.selection.anchor.line,8);
        assert.equal(active.selection.anchor.character,27);
        assert.equal(active.selection.isReversed,true);
        const keyword='ПодключитьВнешнююКомпоненту';
        attachmentText=doc.getText().replace(/\r\n/g,'\n');
        report.source_rss_before=process.memoryUsage().rss;
        await mark('attachment',async()=>{
          await run('rentgen.revealAttachment');
          await waitAt(1,4+keyword.length);
          assert.equal(active.selection.start.line,1);
          assert.equal(active.selection.start.character,4);
          assert.equal(doc.getText(active.selection),keyword);
        });
        report.attachment_source=ref.raw_sha256;
        report.attachment_verified=true;
        await mark('attachment_back',async()=>{
          await run('rentgen.returnToComponentCall');
          await waitAt(8,19);
          assert.equal(active.selection.anchor.line,8);
          assert.equal(active.selection.anchor.character,27);
          assert.equal(active.selection.isReversed,true);
          assert.deepEqual(api.revisionBinding(doc.uri),{ref,receipt:null});
        });
        report.attachment_back_verified=true;
        report.source_rss_after=process.memoryUsage().rss;
        report.checkpoint='attachment-return';
        const prior=(await waitForModel(await api.openSourceRef(scenario.ref))).document;
        assert.deepEqual(api.revisionBinding(prior.uri),{ref:scenario.ref,receipt:null});
        assert.equal(createHash('sha256').update(prior.getText()).digest('hex'),scenario.original_sha256);
        report.attachment_returned=true;
      }
      await mark('edit',()=>run('rentgen.editSource',item.token,{title:'Shell comparison'}));
      if (!trial.durable) {
        // Probe a different in-memory version in the existing disposable
        // editor session. The regular edit and save below still run in full.
        report.checkpoint='attachment-edit';
        const active=vscode.window.activeTextEditor,doc=active.document;
        assert.equal(doc.uri.scheme,'file');
        assert.equal(vscode.workspace.getConfiguration('files',doc.uri).get('autoSave'),'off');
        const disk=await fs.readFile(doc.uri.fsPath);
        assert.equal(createHash('sha256').update(disk).digest('hex'),scenario.original_sha256);
        const replacement='// working copy\n'+attachmentText;
        const change=new vscode.WorkspaceEdit();
        change.replace(doc.uri,new vscode.Range(doc.positionAt(0),doc.positionAt(doc.getText().length)),replacement);
        assert.ok(await vscode.workspace.applyEdit(change));
        const version=doc.version, saved=api.workbenchSnapshot();
        const at=async(line,start,end)=>{
          const until=Date.now()+2500;
          while (active.selection.anchor.line!==line || active.selection.anchor.character!==start ||
              active.selection.active.line!==line || active.selection.active.character!==end) {
            if (Date.now()>=until) throw new Error('ATTACHMENT_EDIT_POSITION');
            await new Promise(resolve=>setTimeout(resolve,25));
          }
          assert.equal(vscode.window.activeTextEditor,active);
          assert.equal(active.document,doc);
          assert.ok(doc.isDirty && !doc.isClosed);
          assert.equal(doc.version,version);
          assert.equal(doc.getText().replace(/\r\n/g,'\n'),replacement);
          assert.deepEqual(api.workbenchSnapshot(),saved);
        };
        active.selection=new vscode.Selection(9,27,9,19);
        await at(9,27,19);
        assert.ok(doc.lineAt(9).text.slice(13).startsWith('РассчитатьСрок('));
        const keyword='ПодключитьВнешнююКомпоненту';
        report.edit_rss_before=process.memoryUsage().rss;
        await mark('attachment_edit',async()=>{
          await run('rentgen.revealAttachment');
          await at(2,4,4+keyword.length);
          assert.equal(doc.getText(active.selection),keyword);
        });
        await mark('attachment_edit_back',async()=>{
          await run('rentgen.returnToComponentCall');
          await at(9,27,19);
          assert.equal(active.selection.isReversed,true);
        });
        report.edit_rss_after=process.memoryUsage().rss;
        assert.deepEqual(await fs.readFile(doc.uri.fsPath),disk);
        report.working_source=createHash('sha256').update(replacement).digest('hex');
        report.working_dirty_retained=true;
        report.working_disk_unchanged=true;
        report.working_selection_restored=true;
      }
      report.checkpoint = 'replace';
      await replace(vscode.window.activeTextEditor.document,scenario.edited);
      try {
        breakpointProbe(vscode.window.activeTextEditor.document.uri);
        report.breakpoints = 'added-removed';
      } catch (error) {
        report.breakpoints = failure(error);
      }
      const saved = await mark('save',()=>run('rentgen.saveDraftEdit'));
      assert.equal(saved.status,'saved');
      assert.equal(saved.receipt.revision,1);
      await api.refreshDrafts();
      const row = (await api.drafts()).find(r=>r.receipt?.draft_id===saved.receipt.draft_id);
      assert.deepEqual(row.receipt,saved.receipt);
      await mark('draft',()=>run('rentgen.openSelection',row.token));
      const selection = api.workbenchSnapshot().selection;
      assert.equal(selection.kind,'draft');
      assert.equal(selection.draft_id,saved.receipt.draft_id);
      await write('expected',{selection,receipt:saved.receipt,pid:process.pid});
      await mark('diagnostics',async()=>{
        const result = await run('rentgen.bslCheck',row.token);
        report.checkpoint = 'published-diagnostics';
        const verified = await problems(api,row.receipt,result);
        report.diagnostics_count = verified.diagnostics;
      });
      if (trial.delayed) {
        // An additional observation across Theia's periodic storage flush.
        // This wait is outside the measured commands and the product.
        await mark('idle',()=>new Promise(resolve=>setTimeout(resolve,75000)));
        assert.deepEqual(api.workbenchSnapshot().selection,selection);
      }
    }
    report.checkpoint='complete';
    report.passed=true;
  } catch (error) {
    if (phase==='nav-peer') report.focus=focusSnapshot();
    if (visible?.diagnostic) report.visible=visible.diagnostic();
    report.error=failure(error);
    if (['BSL_PROBLEMS_MISMATCH','TRUST_REQUIRED','BSL_REQUIRES_DEV8','BSL_CANCELLED','UNKNOWN_VIEW_HANDLE',
      'EDIT_BUFFER_CHANGED','SOURCE_REF_MISMATCH','UNKNOWN_EDIT_DOCUMENT','PROJECT_FORBIDDEN'].includes(error.message))
      report.reason=error.message;
  } finally {
    if (publication && !report.editor_publication) report.editor_publication=publication.finish('failed');
    peer?.dispose();
    report.host_rss_bytes = process.memoryUsage().rss;
    await write('result-'+phase,report);
  }
};
