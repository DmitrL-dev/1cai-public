'use strict';
// This module is loaded only by the real Electron Extension Host, never a mock.
const vscode = require('vscode');
const fs = require('node:fs/promises');
const path = require('node:path');
const assert = require('node:assert/strict');
const {createHash, randomUUID} = require('node:crypto');
const {execFile} = require('node:child_process');
const {promisify} = require('node:util');
const {checkpoint, failure} = require('./phase.cjs');
const {start} = require('./activation.cjs');
const execute = promisify(execFile);
const sha = value => createHash('sha256').update(value).digest('hex');
const read = async file => JSON.parse(await fs.readFile(file, 'utf8'));
const write = async (file, value) => fs.writeFile(file, JSON.stringify(value, null, 2) + '\n', {flag: 'wx'});
// VS Code URI.fsPath lowercases Windows drive letters; Python paths need not.
const editorPath = value => path.resolve(vscode.Uri.file(value).fsPath);
// Normal workspace persistence is required for the restart experiment. The
// --extensionTestsPath runner deliberately selects in-memory editor storage.
// A normal quit still needs the strict private phase receipt to qualify success.
exports.activate = () => start(process.env.RENTGEN_SHELL_TRIAL
  ? () => require('./compare.cjs').run({moduleRow,replace,problems})
  : exports.run, async () => {
    if (process.env.RENTGEN_SHELL_TRIAL && (await vscode.commands.getCommands()).includes('close.window')) {
      return vscode.commands.executeCommand('close.window');
    }
    return vscode.commands.executeCommand('workbench.action.quit');
  });

function cliFor(config) {
  return async (command, ...extra) => {
    const result = await execute(config.python, ['-I', '-m', 'rentgen_core', command,
      '--registry', config.registry, '--project', config.project_id, ...extra.map(String)],
    {windowsHide: true, timeout: 90000, maxBuffer: 2097153, encoding: 'utf8'});
    const envelope = JSON.parse(result.stdout);
    assert.ok(!envelope.error && Object.hasOwn(envelope, 'result'));
    return envelope.result;
  };
}

async function replace(document, text, beforeSave) {
  assert.equal(document.uri.scheme, 'file');
  const edit = new vscode.WorkspaceEdit();
  edit.replace(document.uri, new vscode.Range(document.positionAt(0), document.positionAt(document.getText().length)), text);
  assert.equal(await vscode.workspace.applyEdit(edit), true);
  assert.equal(document.getText(), text);
  if (beforeSave) await beforeSave();
  assert.equal(await document.save(), true);
  assert.equal(document.isDirty, false);
}

async function checkedInputs(api,selected,savedBytes) {
  const before=api.selectedSnapshot();
  const checked=await api.verifyRetainedInputs();
  assert.equal(checked.scope,'retained-input-verification-v1');
  for(const key of ['origin','editor','saved_sha256','module_input_id','build_inputs_id'])
    assert.equal(checked[key],selected[key]);
  assert.equal(checked.selected_snapshot,selected.identity.snapshot);
  assert.equal(checked.saved_bytes,selected.source_set.other_bytes+savedBytes);
  assert.equal(checked.save_unresolved,false);
  assert.equal(checked.live_verified,false);
  assert.equal(checked.write_allowed,false);
  const proof=checked.verification;
  assert.equal(proof.scope,'verified-retained-sources-v1');
  assert.equal(proof.files,14);
  assert.equal(proof.source_set_id,selected.source_set.source_set_id);
  assert.equal(proof.bytes,selected.source_set.other_bytes+proof.module_bytes);
  assert.equal(proof.live_verified,false);
  assert.equal(proof.write_allowed,false);
  assert.deepEqual(api.selectedSnapshot(),before);
  return proof;
}

async function compareInputs(api,selected,snapshot,moduleMatches,otherFilesMatch) {
  const before=api.selectedSnapshot();
  const comparison=await api.compareRetainedInputs();
  assert.equal(comparison.scope,'retained-input-comparison-v1');
  assert.equal(comparison.origin,selected.origin);
  assert.equal(comparison.editor,selected.editor);
  assert.equal(comparison.saved_sha256,selected.saved_sha256);
  assert.equal(comparison.selected_inputs_id,selected.build_inputs_id);
  assert.deepEqual(comparison.head.snapshot,snapshot);
  assert.equal(comparison.same_snapshot,selected.identity.snapshot===snapshot.snapshot_id);
  assert.equal(comparison.module_matches,moduleMatches);
  assert.equal(comparison.descriptors_match,true);
  assert.equal(comparison.object_matches,true);
  assert.equal(comparison.other_files_match,otherFilesMatch);
  assert.equal(comparison.inputs_match,moduleMatches && otherFilesMatch);
  assert.equal(comparison.save_unresolved,false);
  assert.equal(comparison.live_verified,false);
  assert.equal(comparison.write_allowed,false);
  assert.deepEqual(api.selectedSnapshot(),before);
  return comparison.head_inputs_id;
}

async function revision(api, origin, editor, saved) {
  const result = await api.revisionStatus();
  assert.equal(result.origin, origin);
  assert.equal(result.editor, editor);
  assert.equal(result.saved_sha256, saved);
  assert.match(result.module_input_id,/^[a-f0-9]{64}$/);
  assert.match(result.build_inputs_id,/^[a-f0-9]{64}$/);
  assert.equal(result.source_set.scope,'retained-sources-v1');
  assert.equal(result.source_set.files,14);
  assert.equal(result.source_set.layers,3);
  assert.match(result.source_set.source_set_id,/^[a-f0-9]{64}$/);
  if(origin==='snapshot')assert.equal(result.source_set.snapshot_input_id,result.module_input_id);
  assert.equal(result.build, 'unobserved');
  assert.equal(result.database, 'unobserved');
  assert.equal(result.receipts_match, false);
  assert.equal(result.live_verified, false);
  return result;
}

function descriptor(result, ref) {
  const {identity} = result;
  const layer = ref.layer_id;
  const edt = layer === 'edt';
  const suffix = layer === 'base' ? '1' : '2';
  assert.equal(identity.snapshot, ref.snapshot.snapshot_id);
  assert.equal(identity.project_id, ref.snapshot.project_id);
  assert.equal(identity.path, layer+'/'+ref.relative_path);
  assert.equal(identity.sha256, ref.raw_sha256);
  assert.equal(identity.source_format, edt ? 'edt' : 'designer_xml');
  assert.equal(identity.encoding, edt ? 'mdo' : 'xml');
  assert.equal(identity.object.kind,'Form');
  assert.equal(identity.object.name,'Item');
  assert.equal(identity.object.uuid, edt ? '512b3395-962c-45c1-873c-999123d430c9' :
    'adc52bb8-354f-427a-9de7-0e6dc8114a0'+suffix);
  assert.equal(identity.owner.uuid, edt ? '7990fb77-09a4-41f7-bc86-02482542b7cb' :
    '6d493a08-e8f2-4c4b-a94b-0e5ef9e6133'+suffix);
  const mdo = 'edt/Catalogs/EdtProducts/EdtProducts.mdo';
  assert.equal(identity.owner.path, edt ? mdo : layer+'/Documents/Order.xml');
  assert.equal(identity.object.path, edt ? mdo : layer+'/Documents/Order/Forms/Item.xml');
  assert.equal(identity.object.sha256 === identity.owner.sha256,edt);
}

// Each barrier is an atomic directory creation in the new private CI profile.
async function barrier(root, name, otherPhase, attempts = 600) {
  for (let n = 0; n < attempts; n++) {
    const files = await fs.readdir(root);
    if (files.includes(name)) return;
    if (files.includes('phase-' + otherPhase + '.json')) throw new Error('EDITOR_PEER_EXITED');
    await new Promise(resolve => setTimeout(resolve, 250));
  }
  throw Object.assign(new Error('EDITOR_BARRIER_TIMEOUT'), {code:'ETIMEDOUT'});
}

// This host uses a second profile, project, and workspace. Only the installed
// binaries, registry, and OS reader are shared with the restarting editor.
async function projectWindow(api, config, scenario, root, report) {
  checkpoint(report, 'project-peer.open');
  const primary = path.join(path.dirname(root), 'profile');
  const cli = cliFor(config);
  const {ref, other} = scenario;
  assert.equal(ref.layer_id, 'base');
  assert.equal(ref.layer_id, other.layer_id);
  assert.equal(ref.relative_path, other.relative_path);
  assert.equal(ref.snapshot.project_id, config.project_id);
  assert.notEqual(ref.snapshot.project_id, other.snapshot.project_id);
  assert.notEqual(ref.snapshot.snapshot_id, other.snapshot.snapshot_id);
  assert.notEqual(ref.raw_sha256, other.raw_sha256);
  const membership = await cli('membership-list');
  assert.deepEqual(await cli('project-head'), scenario.head);
  await api.selectSnapshot(ref.snapshot);
  const row = (await api.sources()).find(item =>
    item.ref?.relative_path === ref.relative_path && item.ref.layer_id === ref.layer_id);
  assert.deepEqual(row.ref, ref);
  await vscode.commands.executeCommand('rentgen.openSelection', row.token);
  const editor = vscode.window.activeTextEditor;
  const doc = editor.document;
  const version = doc.version;
  const saved = api.workbenchSnapshot();
  assert.deepEqual(saved.selection, {kind:'source', ref});
  editor.selection = new vscode.Selection(1, 15, 1, 10);
  const check = () => {
    assert.equal(api.ready, true);
    assert.equal(api.projectId, config.project_id);
    assert.deepEqual(api.selectedSnapshot(), ref.snapshot);
    assert.deepEqual(api.workbenchSnapshot(), saved);
    assert.equal(vscode.window.activeTextEditor, editor);
    assert.equal(editor.document, doc);
    assert.ok(!doc.isDirty && !doc.isClosed && vscode.workspace.textDocuments.includes(doc));
    assert.equal(doc.version, version);
    assert.deepEqual(api.revisionBinding(doc.uri).ref, ref);
    assert.equal(sha(Buffer.from(doc.getText())), ref.raw_sha256);
    assert.equal(editor.selections.length, 1);
    assert.equal(editor.selection.isReversed, true);
    assert.equal(doc.getText(editor.selection), 'Probe');
  };
  check();
  report.second_project_opened = true;
  await fs.mkdir(path.join(root, 'project-open'));
  // The first host performs the full restart sequence before revocation.
  // Wait in this editor so both real documents are open at the same time.
  checkpoint(report, 'project-peer.wait');
  await barrier(primary, 'project-blocked', 'restart', 1200);
  const reread = async () => {
    check();
    const before = api.sourceRestoreStatus();
    await vscode.commands.executeCommand('rentgen.reloadWorkbench');
    const after = api.sourceRestoreStatus();
    assert.notEqual(after, before);
    assert.equal(after.path, 'retained');
    assert.equal(after.direct, true);
    check();
    assert.deepEqual(await cli('project-head'), scenario.head);
    assert.deepEqual(await cli('membership-list'), membership);
  };
  checkpoint(report, 'project-peer.refused');
  await reread();
  report.second_project_retained = true;
  checkpoint(report, 'project-peer.references');
  await assert.rejects(api.openSourceRef(other), /PROJECT_MISMATCH/);
  await assert.rejects(api.selectSnapshot({...other.snapshot, project_id:config.project_id}), /SNAPSHOT_NOT_FOUND/);
  check();
  report.foreign_project_refused = true;
  await fs.mkdir(path.join(root, 'project-reread'));
  checkpoint(report, 'project-peer.recovery');
  await barrier(primary, 'project-restored', 'restart');
  await reread();
  report.second_project_rechecked = true;
  await fs.mkdir(path.join(root, 'project-stable'));
}

async function peerWindow(api, scenario, root, report) {
  checkpoint(report, 'peer.open');
  await api.selectSnapshot(scenario.snapshot);
  const mod = await moduleRow(api, scenario);
  await vscode.commands.executeCommand('rentgen.openSelection', mod.token);
  assert.equal(vscode.window.activeTextEditor.selection.active.line, 1);
  assert.equal(api.workbenchIndexStats().scans, 1);
  report.rust_navigation = true;
  await barrier(root, 'first-editing', 'first');
  await api.refreshDrafts();
  const drafts = (await api.drafts()).filter(row => row.receipt);
  assert.equal(drafts.length, 1);
  assert.equal(drafts[0].receipt.revision, 1);
  await vscode.commands.executeCommand('rentgen.editDraft', drafts[0].token);
  const doc = vscode.window.activeTextEditor.document;
  const local = scenario.edited + '// peer edit\r\n';
  await replace(doc, local);
  await fs.mkdir(path.join(root, 'peer-editing'));
  checkpoint(report, 'peer.conflict');
  await barrier(root, 'concurrent-saved', 'first');
  report.peer_overlap = true;
  const result = await vscode.commands.executeCommand('rentgen.saveDraftEdit');
  assert.equal(result.status, 'unresolved');
  assert.equal(result.error, 'DRAFT_CONFLICT');
  assert.equal(doc.getText(), local);
  report.stale_refused = true;
  await fs.mkdir(path.join(root, 'peer-refused'));
}

async function moduleRow(api, scenario, layer = 'base') {
  const groups = await api.metadataSearch('Срок поставки');
  assert.ok(groups.length > 0 && groups.every(row => row.kind === 'metadata-type'));
  const rows = (await Promise.all(groups.map(group => api.metadataChildren(group.token)))).flat();
  assert.deepEqual(rows.map(row => row.object.source_ref.layer_id).sort(), ['addon', 'base']);
  assert.ok(rows.every(row => row.object.name === 'Order' && row.object.matched_field.name === 'DueDate'));
  const object = rows.find(row => row.object.source_ref.layer_id === layer);
  assert.ok(object, 'Real metadata search did not find the owned descriptor');
  const children = await api.metadataChildren(object.token);
  const module = children.find(row => row.kind === 'source' && row.ref.relative_path === scenario.module && row.handler === (layer === 'base' ? 'Probe' : 'Other'));
  assert.ok(module, 'Metadata object did not mint the expected module handle');
  if (layer === 'base') assert.deepEqual(module.ref, scenario.ref);
  assert.equal(module.ref.layer_id, layer);
  assert.deepEqual(module.ref.snapshot, scenario.snapshot);
  return module;
}

async function interruptedBsl(api,id,receipt) {
  const before=await api.bslRuns();
  assert.ok(before.some(run=>run.id===id));
  const recovered=await api.bslStatus(id);
  assert.deepEqual(recovered.receipt,receipt);
  assert.equal(recovered.run_id,id);
  assert.equal(recovered.status,'incomplete');
  assert.equal(recovered.report,undefined);
  assert.deepEqual(recovered.recovery,{schema:1,state:'outcome_unknown',dispatch_attempted:true,
    cancel_requested:true,automatic_retry:false,evidence:'local_unattested'});
  assert.equal(api.activeBslRun(),null);
  assert.deepEqual(await api.bslRuns(),before);
}

async function cancelSubmittedBsl(api,token,receipt) {
  const run=vscode.commands.executeCommand.bind(vscode.commands);
  const before=await api.bslRuns();
  const pending=run('rentgen.bslCheck',token).then(value=>({value}),error=>({error}));
  let id;
  for(let i=0;i<600;i++){
    id=api.activeBslRun();
    if(id)break;
    await new Promise(resolve=>setTimeout(resolve,50));
  }
  assert.ok(id && !before.some(item=>item.id===id));
  assert.equal(await run('rentgen.cancelBslCheck',randomUUID()),false);
  assert.equal(await run('rentgen.cancelBslCheck',id),true);
  const reply=await pending;
  assert.ok(reply.error);
  assert.equal((await api.bslRuns()).length,before.length+1);
  await interruptedBsl(api,id,receipt);
  return id;
}

async function problems(api, receipt, result) {
  assert.equal(result.status, 'completed');
  assert.deepEqual(result.receipt, receipt);
  const analysis = result.report.diagnostic.analysis;
  assert.equal(analysis.status, 'completed');
  assert.equal(analysis.runtime_verified, true);
  assert.equal(result.report.diagnostic.proposal_content_id, receipt.proposal_content_id);
  assert.equal(result.report.tests.status, 'not_run');
  assert.equal(result.report.apply.status, 'unavailable');
  assert.ok(analysis.diagnostics.some(item => item.code === 'DeprecatedMessage'));
  const exact = await api.draftDocument(receipt);
  assert.deepEqual(exact.receipt, receipt);
  const document = await vscode.workspace.openTextDocument(exact.uri);
  assert.equal(sha(Buffer.from(document.getText(), 'utf8')), analysis.candidate_sha256);
  const displayed = vscode.languages.getDiagnostics(exact.uri);
  assert.equal(displayed.length, analysis.diagnostics.length, 'Problems must target the exact saved revision');
  for (const item of analysis.diagnostics) {
    assert.ok(displayed.some(d => (typeof d.code === 'object' ? d.code.value : d.code) === item.code &&
      d.range.start.line === item.start.line && d.range.start.character === item.start.character &&
      d.range.end.line === item.end.line && d.range.end.character === item.end.character), 'Missing bound diagnostic ' + item.code);
  }
  return {candidate_sha256: analysis.candidate_sha256, diagnostics: displayed.length,
    profile_id: analysis.profile_id, report_sha256: analysis.report_sha256,
    runtime_manifest_sha256: analysis.runtime_manifest_sha256};
}

async function proposal(cli, root, ref, text, label) {
  const refFile = path.join(root, label + '-ref.json');
  const replacement = path.join(root, label + '-replacement.bsl');
  await write(refFile, ref);
  await fs.writeFile(replacement, text, {flag: 'wx'});
  return (await cli('proposal-create', '--snapshot', ref.snapshot.snapshot_id,
    '--source-ref-json', refFile, '--replacement-file', replacement)).proposal;
}

async function prepareUpdates(cli, root, scenario) {
  const id = randomUUID(), receipts = [];
  for (const [index,text] of [
    scenario.update_base.replace('Value = 10;', 'Value = 11;'),
    scenario.update_base.replace('Value = 10;', 'Value = 12;').replace('Return 20;', 'Return 90;'),
  ].entries()) {
    const label = 'update-'+index;
    const item = await proposal(cli,root,scenario.update_ref,text,label);
    const file = path.join(root,label+'-proposal.json');
    await write(file,item);
    const saved = await cli('draft-save','--draft-id',id,'--operation-id',randomUUID(),
      '--expected-revision',index,'--snapshot',scenario.snapshot.snapshot_id,'--proposal-json',file,
      '--title','Saved block changes');
    assert.equal(saved.revision,index+1);
    assert.deepEqual(saved.source_ref,scenario.update_ref);
    receipts.push(saved);
  }
  return receipts;
}

function gitProof(result,base,upstream,base_commit,tip_commit,plan_id) {
  const {git_base:git,correlation}=result;
  assert.equal(git.merge_base,base_commit);
  assert.deepEqual(git.head,upstream);
  assert.equal(git.git_ancestry_verified,true);
  for (const name of ['vendor_verified','capture_origin_verified','live_verified','write_allowed','full_tree_verified'])
    assert.equal(git[name],false);
  for (const [row,commit,snapshot] of [[git.base,base_commit,base],[git.upstream,tip_commit,upstream.snapshot]]) {
    assert.equal(row.commit,commit);
    assert.deepEqual(row.snapshot,snapshot);
    assert.equal(row.files,14);
    assert.equal(row.git_metadata_files,0);
    assert.equal(row.tree_entries_outside_snapshot,0);
    assert.equal(row.tree_entries_outside_layers,0);
  }
  assert.equal(correlation.plan_id,plan_id);
  assert.equal(correlation.evidence_id,git.evidence_id);
  assert.equal(correlation.write_allowed,false);
  assert.equal(correlation.live_verified,false);
  return correlation;
}

async function checkGitReturn(scenario,plan,row,report) {
  checkpoint(report,'restart.git-return');
  const file=path.join(scenario.workspace,'owned-git-return.txt');
  await fs.writeFile(file,'original\n',{flag:'wx'});
  const doc=await vscode.workspace.openTextDocument(vscode.Uri.file(file));
  const editor=await vscode.window.showTextDocument(doc,{preview:false});
  assert.equal(await editor.edit(edit=>edit.insert(doc.positionAt(0),'local ')),true);
  const version=doc.version;
  editor.selection=new vscode.Selection(0,6,0,0);
  const intact=async()=>{
    assert.equal(vscode.window.activeTextEditor,editor);
    assert.equal(editor.document,doc);
    assert.equal(doc.isDirty,true);
    assert.equal(doc.version,version);
    assert.equal(doc.getText(),'local original\n');
    assert.equal(editor.selection.isReversed,true);
    assert.equal(doc.getText(editor.selection),'local ');
    assert.equal(await fs.readFile(file,'utf8'),'original\n');
  };
  await intact();
  const index=plan.items.findIndex(item=>item.path===row);
  assert.ok(index>=0);
  // Exercise the actual picker and the editor action bound to Escape.
  // This does not simulate or certify a physical keyboard.
  const command=vscode.commands.executeCommand('rentgen.returnToGitPlan');
  let closed=false;
  for(let i=0;i<80 && !closed;i++) {
    closed=await Promise.race([command.then(()=>true),new Promise(resolve=>setTimeout(()=>resolve(false),250))]);
    if(!closed) await vscode.commands.executeCommand('workbench.action.closeQuickOpen');
  }
  assert.equal(closed,true);
  assert.deepEqual(await command,{cancelled:true,index,plan_id:plan.plan_id});
  await intact();
  report.git_return_dirty=true;
  assert.equal(await doc.save(),true);
  assert.equal(await fs.readFile(file,'utf8'),'local original\n');
}

async function checkUpdates(api,cli,scenario,expected,report) {
  const comparisons=[];
  // A third owned capture keeps the first pair's single-file delta intact.
  const file=path.join(scenario.source,scenario.update_ref.relative_path);
  assert.equal(sha(await fs.readFile(file)),scenario.update_ref.raw_sha256);
  const incoming=scenario.update_base.replace('Return 20;', 'Return 21;');
  const merged=incoming.replace('Value = 10;', 'Value = 11;');
  await fs.writeFile(file,incoming);
  await cli('capture','--scanner',scenario.scanner);
  const head=await cli('project-head');
  assert.notEqual(head.snapshot.snapshot_id,expected.newer_head.snapshot.snapshot_id);
  const history=()=>cli('draft-history','--draft-id',expected.updates[0].draft_id);
  const previous=await history();
  assert.equal(previous.items.length,2);
  const selection=api.workbenchSnapshot();
  checkpoint(report,'restart.git-base');
  const {base_commit,intermediate_commit,tip_commit}=scenario.git;
  assert.deepEqual(api.selectedSnapshot(),expected.newer_head.snapshot);
  const selected=await vscode.commands.executeCommand('rentgen.verifyGitBase',{base_commit:intermediate_commit,tip_commit});
  const standalone=gitProof(selected,expected.newer_head.snapshot,head,intermediate_commit,tip_commit,null);
  assert.deepEqual(api.workbenchSnapshot(),selection);
  const filePins={base_commit,tip_commit,base_snapshot:scenario.snapshot.snapshot_id,
    current_commit:scenario.git.current_commit};
  // The middle commit has identical files but would be its own merge base.
  await assert.rejects(vscode.commands.executeCommand('rentgen.reviewGitPlan',
    {...filePins,current_commit:intermediate_commit}),/GIT_MERGE_BASE_MISMATCH/);
  const files=await vscode.commands.executeCommand('rentgen.reviewGitPlan',filePins);
  assert.equal(files.correlation.scope,'git-plan-selection-v3');
  assert.equal(files.correlation.write_allowed,false);
  assert.equal(files.correlation.evidence_id,files.git_base.evidence_id);
  assert.equal(files.correlation.plan_id,files.git_base.plan.plan_id);
  assert.equal(files.correlation.next_cursor,null);
  assert.deepEqual(files.git_base.current.snapshot,expected.newer_head.snapshot);
  assert.equal(files.git_base.current.commit,filePins.current_commit);
  assert.deepEqual(files.git_base.plan.counts,
    {unchanged:12,same_change:1,keep_current:0,take_upstream:1,conflict:0});
  assert.deepEqual(files.git_base.plan.items.map(r=>[r.path,r.action]),[
    ['base/'+scenario.update_ref.relative_path,'take_upstream'],['base/'+scenario.ref.relative_path,'same_change']]);
  assert.equal(files.correlation.items.length,2);
  const inspect=async (ref,uuid,owner)=>{
    const path='base/'+ref.relative_path;
    const {git_base,correlation}=await vscode.commands.executeCommand('rentgen.reviewGitPlan',
      filePins,{path,plan_id:files.correlation.plan_id});
    assert.deepEqual(git_base,files.git_base);
    const review=correlation.module_review;
    assert.equal(review.path,path);
    assert.equal(review.state,'same_identity');
    assert.equal(review.evidence_id,files.correlation.evidence_id);
    assert.equal(review.write_allowed,false);
    assert.equal(review.vendor_verified,false);
    assert.equal(review.descriptors_match,true);
    assert.equal(new Set(['base','current','upstream'].map(role=>{
      const side=review[role];
      assert.equal(side.layer_root,'base');
      assert.equal(side.layer_kind,'base');
      assert.equal(side.identity.snapshot,git_base[role].snapshot.snapshot_id);
      assert.equal(side.identity.object.uuid,uuid);
      assert.equal(side.identity.owner?.uuid,owner);
      assert.ok(correlation.module_display.detail.includes(uuid));
      if (owner) assert.ok(correlation.module_display.detail.includes(owner));
      return side.module_input_id;
    })).size,3);
    return review.review_id;
  };
  const common_review_id=await inspect(scenario.update_ref,'e907b315-5664-4ac4-b783-83cb92ddb542');
  const form_review_id=await inspect(scenario.ref,'adc52bb8-354f-427a-9de7-0e6dc8114a01',
    '6d493a08-e8f2-4c4b-a94b-0e5ef9e61331');
  assert.notEqual(common_review_id,form_review_id);
  await assert.rejects(vscode.commands.executeCommand('rentgen.reviewGitPlan',filePins,
    {path:'base/'+scenario.ref.relative_path,plan_id:files.git_base.evidence_id}),/GIT_PLAN_SELECTION_MISMATCH/);
  assert.deepEqual(api.workbenchSnapshot(),selection);
  // A fourth retained snapshot has the same form UUID under its earlier name.
  // The two other layers change their metadata without touching the BSL.
  const previousPins={...filePins,base_snapshot:scenario.git.ancestor_snapshot,
    base_commit:scenario.git.ancestor_commit,current_commit:scenario.git.renamed_commit};
  const prior=await vscode.commands.executeCommand('rentgen.reviewGitPlan',previousPins);
  const renamed_plan_id=prior.correlation.plan_id, renamed_evidence_id=prior.correlation.evidence_id;
  assert.notEqual(renamed_plan_id,files.correlation.plan_id);
  assert.equal(prior.git_base.plan.total_paths,19);
  assert.deepEqual(prior.git_base.plan.counts,
    {unchanged:6,same_change:12,keep_current:0,take_upstream:0,conflict:1});
  const historic=async (path,mode)=>{
    const step=await vscode.commands.executeCommand('rentgen.reviewGitPlan',previousPins,
      {path,plan_id:renamed_plan_id,...mode});
    assert.deepEqual(step.git_base,prior.git_base);
    const result=step.correlation.module_review;
    assert.equal(result.plan_id,renamed_plan_id);
    assert.equal(result.evidence_id,renamed_evidence_id);
    assert.equal(result.action,'same_change');
    assert.equal(result.write_allowed,false);
    assert.equal(result.live_verified,false);
    assert.equal(result.vendor_verified,false);
    assert.ok(step.correlation.module_display.detail.includes('Только чтение'));
    return result;
  };
  const actual='base/'+scenario.ref.relative_path, earlier=actual.replace('/Item/','/Entry/');
  const moved=await historic(earlier,{follow_moves:true});
  assert.equal(moved.state,'path_changed');
  assert.deepEqual(moved.locations,{base:earlier,current:actual,upstream:actual});
  assert.equal(moved.base.identity.object.name,'Entry');
  assert.equal(moved.current.identity.object.name,'Item');
  assert.equal(moved.descriptors_match,false);
  const move_review_id=moved.review_id;
  const checkLink=(row,uuid,owner)=>{
    const ids=new Set();
    for (const role of ['base','current','upstream']){
      const side=row[role];
      assert.equal(side.identity.snapshot,prior.git_base[role].snapshot.snapshot_id);
      assert.equal(side.identity.object.uuid,uuid);
      assert.equal(side.identity.owner.uuid,owner);
      ids.add(side.module_input_id);
    }
    assert.equal(ids.size,3);
  };
  checkLink(moved,'adc52bb8-354f-427a-9de7-0e6dc8114a01','6d493a08-e8f2-4c4b-a94b-0e5ef9e61331');
  const description=async (descriptor,module,uuid,owner)=>{
    assert.ok(!prior.git_base.plan.items.some(row=>row.path===module));
    const review=await historic(descriptor,{descriptor:true});
    assert.equal(review.modules.length,1);
    const [row]=review.modules;
    assert.equal(row.state,'same_identity');
    assert.equal(row.path,module);
    assert.equal(row.same_bsl,true);
    assert.equal(row.descriptors_match,false);
    checkLink(row,uuid,owner);
    return review.review_id;
  };
  const xml_review_id=await description('addon/Documents/Order.xml','addon/'+scenario.ref.relative_path,
    'adc52bb8-354f-427a-9de7-0e6dc8114a02','6d493a08-e8f2-4c4b-a94b-0e5ef9e61332');
  const edt_review_id=await description('edt/Catalogs/EdtProducts/EdtProducts.mdo',
    'edt/Catalogs/EdtProducts/Forms/Item/Module.bsl','512b3395-962c-45c1-873c-999123d430c9',
    '7990fb77-09a4-41f7-bc86-02482542b7cb');
  const commonThen='addon/'+scenario.update_ref.relative_path, commonNow='base/'+scenario.update_ref.relative_path;
  const unconfirmed=await historic(commonThen,{follow_moves:true});
  assert.equal(unconfirmed.state,'presence_changed');
  const transfer={follow_moves:true,current_layer:'base',upstream_layer:'base'};
  const changedLayer=await historic(commonThen,transfer);
  assert.equal(changedLayer.state,'layer_changed');
  assert.deepEqual(changedLayer.locations,{base:commonThen,current:commonNow,upstream:commonNow});
  assert.equal(changedLayer.layers_match,false);
  assert.equal(changedLayer.current.identity.object.uuid,'e907b315-5664-4ac4-b783-83cb92ddb542');
  assert.notEqual(changedLayer.current.identity.sha256,changedLayer.upstream.identity.sha256);
  assert.equal(prior.git_base.plan.items.find(row=>row.path===commonNow).action,'conflict');
  const layer_review_id=changedLayer.review_id;
  await checkGitReturn(scenario,prior.git_base.plan,commonThen,report);
  checkpoint(report,'restart.git-base');
  await assert.rejects(vscode.commands.executeCommand('rentgen.reviewGitPlan',previousPins,
    {path:commonThen,plan_id:renamed_plan_id,...transfer,current_layer:'edt'}),/GIT_LAYER_TARGET_UNAVAILABLE/);
  await assert.rejects(vscode.commands.executeCommand('rentgen.reviewGitPlan',previousPins,
    {path:earlier,plan_id:files.correlation.plan_id,follow_moves:true}),/GIT_PLAN_SELECTION_MISMATCH/);
  assert.deepEqual(api.workbenchSnapshot(),selection);
  async function savedSide(left,plan,text,request) {
    const {preview_commit,resolution_commit}=scenario.git;
    await vscode.window.showTextDocument(left,{preview:false});
    const seen=new Set(vscode.workspace.textDocuments.map(d=>d.uri.toString()));
    const opened=()=>vscode.workspace.textDocuments.filter(d=>d.uri.scheme==='rentgen-bsl-update' && !seen.has(d.uri.toString()));
    if (!request) {
      await assert.rejects(vscode.commands.executeCommand('rentgen.previewBslWithGit',
        {base_commit,tip_commit,draft_commit:resolution_commit}),/GIT_TREE_MISMATCH/);
      assert.deepEqual(opened(),[]);
    }
    const pins={base_commit,tip_commit,draft_commit:request?resolution_commit:preview_commit};
    const result=request ? await vscode.commands.executeCommand('rentgen.resolveBslWithGit',pins,request)
      : await vscode.commands.executeCommand('rentgen.previewBslWithGit',pins);
    assert.deepEqual(result.plan,plan);
    const proof=gitProof(result,scenario.snapshot,head,base_commit,tip_commit,plan.plan_id);
    assert.equal(proof.scope,'git-merge-selection-v2');
    assert.equal(result.git_base.tracked_files_verified,true);
    assert.equal(result.git_base.current.files,14);
    assert.equal(result.git_base.current.commit,pins.draft_commit);
    assert.deepEqual(result.git_base.current.draft,plan.inputs.draft);
    assert.equal(result.git_base.current.proposal_content_id,plan.inputs.proposal_content_id);
    assert.notEqual(proof.evidence_id,report.git_proof.evidence_id);
    assert.equal(opened().length,1);
    assert.equal(opened()[0].getText(),text);
    assert.equal(opened()[0].isDirty,false);
    comparisons.push(opened()[0]);
    assert.equal(left.isDirty,false);
    return proof;
  }
  checkpoint(report,'restart.bsl-updates');
  assert.equal(expected.updates.length,2);
  for (const [index,receipt] of expected.updates.entries()) {
    const item=await api.draftDocument(receipt);
    const left=await vscode.workspace.openTextDocument(item.uri);
    assert.equal(left.getText(),item.text);
    await vscode.window.showTextDocument(left,{preview:false});
    const before=new Set(vscode.workspace.textDocuments.map(d=>d.uri.toString()));
    const plan=await vscode.commands.executeCommand('rentgen.previewBslUpdate');
    assert.equal(plan.scope,'bsl-body-preview-v1');
    assert.equal(plan.write_allowed,false);
    assert.equal(plan.live_verified,false);
    assert.equal(plan.ancestry_verified,false);
    assert.equal(plan.inputs.draft.operation_id,receipt.operation_id);
    assert.equal(plan.inputs.draft.revision,index+1);
    assert.equal(plan.inputs.draft.sha256,sha(Buffer.from(item.text)));
    assert.deepEqual(plan.inputs.source_ref,scenario.update_ref);
    assert.deepEqual(plan.inputs.head,head);
    assert.equal(plan.inputs.upstream.sha256,sha(Buffer.from(incoming)));
    assert.equal(plan.inputs.base.object.uuid,'e907b315-5664-4ac4-b783-83cb92ddb542');
    assert.equal(plan.inputs.upstream.object.uuid,plan.inputs.base.object.uuid);
    const docs=vscode.workspace.textDocuments.filter(d=>d.uri.scheme==='rentgen-bsl-update' && !before.has(d.uri.toString()));
    assert.equal(docs.length,1);
    assert.equal(docs[0].isDirty,false);
    comparisons.push(docs[0]);
    assert.equal(left.isDirty,false);
    if (index===0) {
      assert.equal(plan.status,'preview');
      assert.equal(plan.candidate_sha256,sha(Buffer.from(merged)));
      assert.equal(docs[0].getText(),merged);
      assert.deepEqual(plan.expected_diff,{current:[1],upstream:[0]});
      assert.deepEqual(plan.changes.map(c=>[c.name,c.action]),[['Shared','keep_current'],['Amount','take_upstream']]);
      report.bsl_update_preview=true;
      checkpoint(report,'restart.git-preview');
      await vscode.window.showTextDocument(left,{preview:false});
      const seen=new Set(vscode.workspace.textDocuments.map(d=>d.uri.toString()));
      const newPreviews=()=>vscode.workspace.textDocuments.filter(d=>d.uri.scheme==='rentgen-bsl-update' && !seen.has(d.uri.toString()));
      await assert.rejects(vscode.commands.executeCommand('rentgen.previewBslWithGit',
        {base_commit,tip_commit:intermediate_commit}),/GIT_HEAD_CHANGED/);
      assert.deepEqual(newPreviews(),[]);
      const proof=await vscode.commands.executeCommand('rentgen.previewBslWithGit',{base_commit,tip_commit});
      assert.deepEqual(proof.plan,plan);
      const bound=gitProof(proof,scenario.snapshot,head,base_commit,tip_commit,plan.plan_id);
      assert.notEqual(bound.evidence_id,standalone.evidence_id);
      assert.equal(newPreviews().length,1);
      assert.equal(newPreviews()[0].getText(),merged);
      assert.equal(newPreviews()[0].isDirty,false);
      comparisons.push(newPreviews()[0]);
      assert.equal(left.isDirty,false);
      report.git_proof={plan_id:plan.plan_id,comparison_id:bound.comparison_id,evidence_id:bound.evidence_id,
        file_plan_id:files.correlation.plan_id,file_evidence_id:files.correlation.evidence_id,
        common_review_id,form_review_id,renamed_plan_id,renamed_evidence_id,move_review_id,xml_review_id,edt_review_id,layer_review_id,
        selection_id:standalone.comparison_id,selection_evidence_id:standalone.evidence_id};
      const local=await savedSide(left,plan,merged);
      report.git_proof.merge_evidence_id=local.evidence_id;
      report.git_proof.merge_comparison_id=local.comparison_id;
      checkpoint(report,'restart.bsl-updates');
    } else {
      assert.equal(plan.status,'conflict');
      assert.equal(plan.conflicts.length,1);
      assert.equal(plan.conflicts[0].name,'Amount');
      assert.equal(docs[0].getText(),incoming);
      assert.ok(!['candidate','candidate_sha256','expected_diff'].some(key=>Object.hasOwn(plan,key)));
      report.bsl_update_conflict=true;
      // Exercise the command's explicit plan-bound API in an installed host.
      // Human Quick Pick interaction remains a separate acceptance gate.
      const request={schema:1,conflict_plan_id:plan.plan_id,choices:[{index:0,side:'upstream'}]};
      await vscode.window.showTextDocument(left,{preview:false});
      const opened=new Set(vscode.workspace.textDocuments.map(d=>d.uri.toString()));
      await assert.rejects(vscode.commands.executeCommand('rentgen.resolveBslUpdate',
        {...request,conflict_plan_id:'f'.repeat(64)}),/BSL_UPDATE_STALE_DECISION/);
      assert.ok(!vscode.workspace.textDocuments.some(d=>d.uri.scheme==='rentgen-bsl-update' && !opened.has(d.uri.toString())));
      assert.equal(vscode.window.activeTextEditor.document.uri.toString(),left.uri.toString());
      const decision=await vscode.commands.executeCommand('rentgen.resolveBslUpdate',request);
      assert.equal(decision.scope,'bsl-body-resolution-v1');
      assert.equal(decision.status,'preview');
      assert.deepEqual(decision.inputs,plan.inputs);
      assert.deepEqual(decision.resolution,request);
      assert.deepEqual(decision.expected_diff,{current:[1],upstream:[0]});
      assert.deepEqual(decision.changes.map(c=>[c.name,c.action,c.conflict_index??null]),
        [['Shared','keep_current',null],['Amount','take_upstream',0]]);
      assert.equal(decision.write_allowed,false);
      assert.equal(decision.live_verified,false);
      assert.equal(decision.ancestry_verified,false);
      const expectedText=incoming.replace('Value = 10;', 'Value = 12;');
      assert.equal(decision.candidate_sha256,sha(Buffer.from(expectedText)));
      const shown=vscode.workspace.textDocuments.filter(d=>d.uri.scheme==='rentgen-bsl-update' && !opened.has(d.uri.toString()));
      assert.equal(shown.length,1);
      assert.equal(shown[0].isDirty,false);
      assert.equal(shown[0].getText(),expectedText);
      comparisons.push(shown[0]);
      assert.equal(left.getText(),item.text);
      assert.equal(left.isDirty,false);
      report.bsl_update_resolution=true;
      checkpoint(report,'restart.git-resolution');
      await vscode.window.showTextDocument(left,{preview:false});
      const seen=new Set(vscode.workspace.textDocuments.map(d=>d.uri.toString()));
      const proof=await vscode.commands.executeCommand('rentgen.resolveBslWithGit',{base_commit,tip_commit},request);
      assert.deepEqual(proof.plan,decision);
      const bound=gitProof(proof,scenario.snapshot,head,base_commit,tip_commit,decision.plan_id);
      assert.equal(bound.evidence_id,report.git_proof.evidence_id);
      assert.notEqual(bound.comparison_id,report.git_proof.comparison_id);
      const right=vscode.workspace.textDocuments.filter(d=>d.uri.scheme==='rentgen-bsl-update' && !seen.has(d.uri.toString()));
      assert.equal(right.length,1);
      assert.equal(right[0].isDirty,false);
      assert.equal(right[0].getText(),expectedText);
      comparisons.push(right[0]);
      report.git_proof.resolution_id=decision.plan_id;
      report.git_proof.resolution_comparison_id=bound.comparison_id;
      const local=await savedSide(left,decision,expectedText,request);
      assert.notEqual(local.evidence_id,report.git_proof.merge_evidence_id);
      report.git_proof.merge_resolution_evidence_id=local.evidence_id;
      report.git_proof.merge_resolution_comparison_id=local.comparison_id;
      report.git_verified=true;
    }
  }
  assert.deepEqual(await history(),previous);
  assert.deepEqual(await cli('project-head'),head);
  assert.deepEqual(api.workbenchSnapshot(),selection);
  assert.equal(await fs.readFile(file,'utf8'),incoming);
  assert.equal(sha(await fs.readFile(path.join(scenario.source,scenario.module))),expected.current_source_sha256);
  report.bsl_update_read_only=true;
  return comparisons;
}

async function semanticLookup(api, scenario, scanned, report) {
  const page = await api.semanticPage('references', {path:'base/'+scenario.module, name:'Probe'});
  assert.equal(page.snapshot, scenario.snapshot.snapshot_id);
  assert.equal(page.scanned, scanned);
  assert.equal(page.reused, 7 - scanned);
  assert.equal(page.counts.linked, 3);
  assert.equal(page.rows.length, 1);
  const [row] = page.rows;
  assert.equal(row.kind, 'handler');
  assert.equal(row.module_sha256, scenario.ref.raw_sha256);
  assert.throws(() => api.openSemantic({...row}), /SEMANTIC_LOCATION_UNAVAILABLE/);
  await api.openSemantic(row);
  const editor = vscode.window.activeTextEditor;
  assert.equal(editor.selection.active.line, scanned === 1 ? 0 : 1);
  assert.equal(sha(Buffer.from(editor.document.getText())), scenario.ref.raw_sha256);
  const text = await api.semanticPage('text', {name:'Probe'});
  assert.equal(text.snapshot,scenario.snapshot.snapshot_id);
  const expected = scanned === 7 ? 4 : scanned;
  assert.equal(text.scanned,expected);
  assert.equal(text.reused,4 - expected);
  assert.equal(text.total_matches,1);
  const [match] = text.rows;
  assert.equal(match.kind,'text');
  assert.equal(match.sha256,scenario.ref.raw_sha256);
  assert.equal(match.line,scanned === 1 ? 1 : 2);
  assert.equal(match.column,11);
  await api.openSemantic(match);
  const selected = vscode.window.activeTextEditor;
  assert.equal(selected.document.getText(selected.selection),'Probe');
  assert.equal(sha(Buffer.from(selected.document.getText())),scenario.ref.raw_sha256);
  if (scanned === 7) checkpoint(report, 'first.references');
  else checkpoint(report, 'restart.references');
  await followSelectedHandler(api, scenario, selected, scanned === 1 ? 0 : 1, scanned === 7);
  if (scanned === 7) {
    report.selection_opened = true;
    report.selection_cancelled = true;
    checkpoint(report, 'first.semantic');
  } else {
    if (scanned === 0) report.selection_reopened = true;
    else report.selection_delta = true;
    checkpoint(report, 'restart.semantic');
  }
  const comments = await api.semanticPage('text', {name:'Owned form event'});
  assert.equal(comments.scanned,0);
  assert.equal(comments.reused,4);
  assert.equal(comments.total_matches,scanned === 1 ? 1 : 2);
  assert.ok(comments.rows.every(r=>r.kind === 'text' && r.line === 1 && r.column === 4));
  assert.ok(comments.rows.some(r=>r.path === 'addon/'+scenario.module));
  await inspectUnlinked(api,scenario);
}

async function inspectUnlinked(api,scenario) {
  // Each open changes the current selection and invalidates the previous ticket.
  for (const target of ['form','hint']) {
    const page=await api.semanticPage('unlinked');
    assert.equal(page.snapshot,scenario.snapshot.snapshot_id);
    assert.equal(page.scanned,0);
    assert.equal(page.reused,7);
    assert.equal(page.counts.handlers,4);
    assert.equal(page.counts.linked,3);
    assert.equal(page.next_offset,null);
    assert.equal(page.rows.length,1);
    const [row]=page.rows;
    assert.equal(row.path,'addon/Documents/Order/Forms/Item/Ext/Form.xml');
    assert.equal(row.module,'addon/'+scenario.module);
    assert.equal(row.module_sha256,scenario.addon_ref.raw_sha256);
    assert.deepEqual([row.name,row.event_ordinal,row.unresolved,row.evidence,row.form_line,row.hint_line,row.line],
      ['Withdrawn',2,'FORM_HANDLER_NOT_FOUND','COMMENTED_DECLARATION',2,5,null]);
    assert.throws(()=>api.openSemantic(row),/SEMANTIC_LOCATION_UNAVAILABLE/);
    assert.throws(()=>api.openUnlinked({...row},target),/SEMANTIC_LOCATION_UNAVAILABLE/);
    await api.openUnlinked(row,target);
    const editor=vscode.window.activeTextEditor;
    const form=target==='form';
    assert.equal(sha(Buffer.from(editor.document.getText())),form?row.sha256:row.module_sha256);
    assert.equal(editor.selection.active.line,form?1:4);
    assert.equal(editor.selection.active.character,0);
    assert.ok(editor.document.lineAt(editor.selection.active.line).text.includes('Withdrawn'));
    assert.equal(api.workbenchSnapshot().selection.ref.layer_id,'addon');
    assert.throws(()=>api.openUnlinked(row,target),/STALE_SEMANTIC_PAGE/);
  }
}

// Use the installed Quick Input actions. This does not attest a physical key
// press or what an assistive technology announced.
async function followSelectedHandler(api, scenario, selected, line, cold) {
  const command='rentgen.referencesFromSelection';
  if (cold) {
    const before=api.workbenchSnapshot();
    const cancelled=await pickerInput(command,'workbench.action.closeQuickOpen',1);
    assert.equal(cancelled,undefined);
    assert.equal(vscode.window.activeTextEditor,selected);
    assert.equal(selected.document.getText(selected.selection),'Probe');
    assert.deepEqual(api.workbenchSnapshot(),before);
  }
  const [uri]=await pickerInput(command,'workbench.action.acceptSelectedQuickOpenItem',2);
  const {document,selection}=vscode.window.activeTextEditor;
  assert.equal(uri.scheme,'rentgen-view');
  assert.equal(document.uri.toString(),uri.toString());
  assert.notEqual(document.uri.authority,selected.document.uri.authority);
  assert.equal(document.isDirty,false);
  assert.equal(selection.isEmpty,true);
  assert.equal(selection.active.line,line);
  assert.equal(sha(Buffer.from(document.getText())),scenario.ref.raw_sha256);
  assert.deepEqual(api.workbenchSnapshot().selection,{kind:'source',ref:scenario.ref});
}

async function pickerInput(id, action, minimum) {
  const command=vscode.commands.executeCommand(id);
  let presses=0;
  for (;presses<80;presses++) {
    const done=await Promise.race([command.then(()=>true),
      new Promise(resolve=>setTimeout(()=>resolve(false),250))]);
    if (done) break;
    await vscode.commands.executeCommand(action);
  }
  assert.ok(presses>=minimum && presses<80);
  return command;
}

// Drive only the installed picker. The exported flag has no method to
// authorize a replacement. A normal Enter must leave unsaved input alone.
async function chooseRestoration(api, accept) {
  const run=vscode.commands.executeCommand.bind(vscode.commands);
  const command=run('rentgen.restoreEditBuffer');
  const done=command.then(()=>true);
  for (let n=0;n<200 && !api.choosingRestore();n++) {
    const finished=await Promise.race([done,new Promise(resolve=>setTimeout(()=>resolve(false),100))]);
    assert.equal(finished,false);
  }
  assert.equal(api.choosingRestore(),true);
  // Let the extension host enqueue both rows before moving the selection.
  await new Promise(resolve=>setTimeout(resolve,150));
  if (accept) await run('workbench.action.quickOpenSelectNext');
  await run('workbench.action.acceptSelectedQuickOpenItem');
  for (let n=0;n<200;n++) {
    if (await Promise.race([done,new Promise(resolve=>setTimeout(()=>resolve(false),100))])) {
      assert.equal(api.choosingRestore(),false);
      return command;
    }
  }
  await run('workbench.action.closeQuickOpen');
  assert.fail('RESTORE_CHOICE_TIMEOUT');
}

async function restoreAndUndo(api, file, revision, saved, dirty) {
  const editor=vscode.window.activeTextEditor,doc=editor.document;
  const unchanged=async()=>{
    assert.equal(vscode.window.activeTextEditor,editor);
    assert.equal(editor.document,doc);
    assert.equal(doc.isClosed,false);
    assert.equal(doc.uri.scheme,'file');
    assert.equal(doc.getText(),dirty);
    assert.equal(doc.isDirty,true);
    assert.deepEqual(await fs.readFile(file),saved);
  };
  await unchanged();
  const before=doc.version;
  const selections=editor.selections;
  assert.equal(await chooseRestoration(api,false),null);
  await unchanged();
  assert.equal(doc.version,before);
  assert.deepEqual(editor.selections,selections);
  const result=await chooseRestoration(api,true);
  assert.deepEqual(result,{status:'restored',revision});
  assert.ok(doc.version>before);
  assert.deepEqual(Buffer.from(doc.getText(),'utf8'),saved);
  assert.deepEqual(await fs.readFile(file),saved);
  const restored=doc.version;
  await vscode.commands.executeCommand('undo');
  for(let n=0;n<100 && doc.version===restored;n++)
    await new Promise(resolve=>setTimeout(resolve,50));
  assert.ok(doc.version>restored);
  await unchanged();
}

async function openMetadataByInput(api, scenario) {
  const groups=await api.metadataSearch('Срок поставки');
  assert.equal(groups.length,1);
  const objects=await api.metadataChildren(groups[0].token);
  assert.deepEqual(objects.map(row=>row.object.source_ref.layer_id).sort(),['addon','base']);
  assert.ok(objects.every(row=>row.object.name==='Order' && row.object.matched_field.name==='DueDate'));
  const [first]=await api.metadataChildren(objects[0].token);
  assert.equal(first.kind,'source');
  assert.equal(first.ref.relative_path,scenario.module);
  assert.equal(first.ref.layer_id,objects[0].object.source_ref.layer_id);
  const [uri]=await pickerInput('rentgen.pickMetadata','workbench.action.acceptSelectedQuickOpenItem',3);
  const doc=vscode.window.activeTextEditor.document;
  assert.equal(uri.scheme,'rentgen-view');
  assert.equal(doc.uri.toString(),uri.toString());
  assert.equal(doc.isDirty,false);
  assert.equal(sha(Buffer.from(doc.getText())),first.ref.raw_sha256);
  assert.deepEqual(api.workbenchSnapshot().selection,{kind:'source',ref:first.ref});
}

async function cancelMetadataByInput(api, scenario) {
  const editor=vscode.window.activeTextEditor;
  const doc=editor.document, version=doc.version;
  assert.equal(doc.isDirty,true);
  assert.equal(doc.getText(),scenario.edited);
  const saved=api.workbenchSnapshot();
  editor.selection=new vscode.Selection(0,9,0,0);
  assert.equal(doc.getText(editor.selection),'Procedure');
  assert.equal(await pickerInput('rentgen.pickMetadata','workbench.action.closeQuickOpen',1),null);
  assert.equal(vscode.window.activeTextEditor,editor);
  assert.equal(editor.document,doc);
  assert.equal(doc.version,version);
  assert.equal(doc.isDirty,true);
  assert.equal(doc.getText(),scenario.edited);
  assert.equal(editor.selection.isReversed,true);
  assert.equal(doc.getText(editor.selection),'Procedure');
  assert.deepEqual(api.workbenchSnapshot(),saved);
}

async function phaseOne(api, config, scenario, root, report) {
  const cli = cliFor(config);
  checkpoint(report, 'first.snapshot');
  assert.deepEqual(api.selectedSnapshot(), scenario.snapshot);
  await api.selectSnapshot(scenario.snapshot);
  checkpoint(report, 'first.semantic');
  await semanticLookup(api, scenario, 7, report);
  report.unlinked_opened = true;
  report.semantic_cold = true;
  report.text_index = true;
  checkpoint(report, 'first.metadata');
  await openMetadataByInput(api, scenario);
  report.metadata_pick_opened = true;
  const module = await moduleRow(api, scenario);
  report.opened_project = true; report.metadata_search = true;
  checkpoint(report, 'first.forged-handle');
  await assert.rejects(vscode.commands.executeCommand('rentgen.editSource', 'forged-source-handle', {title: 'Refused'}), /UNKNOWN_VIEW_HANDLE/);
  report.forged_handle_refused = true;
  checkpoint(report, 'first.navigation');
  report.open_us = [];
  for (let i = 0; i < 5; i++) {
    const started = process.hrtime.bigint();
    await vscode.commands.executeCommand('rentgen.openSelection', module.token);
    report.open_us.push(Number((process.hrtime.bigint() - started) / 1000n));
    assert.equal(vscode.window.activeTextEditor.selection.active.line, 1);
    assert.equal(sha(Buffer.from(vscode.window.activeTextEditor.document.getText(), 'utf8')), scenario.original_sha256);
  }
  assert.equal(api.workbenchIndexStats().scans, 1);
  assert.ok(api.workbenchIndexStats().hits >= 4);
  report.rust_navigation = true;
  const first = await revision(api, 'snapshot', 'read_only', scenario.original_sha256);
  descriptor(first,scenario.ref);
  checkpoint(report, 'first.cancel');
  const sessionsBefore = await api.editSessions();
  const cancelled = vscode.commands.executeCommand('rentgen.editSource', module.token);
  let done = false;
  for (let i = 0; i < 20 && !done; i++) {
    done = await Promise.race([cancelled.then(() => true), new Promise(resolve => setTimeout(() => resolve(false), 250))]);
    if (!done) await vscode.commands.executeCommand('workbench.action.closeQuickOpen');
  }
  assert.equal(done, true);
  assert.equal(await cancelled, null);
  assert.deepEqual(await api.editSessions(), sessionsBefore);
  await api.refreshDrafts();
  assert.deepEqual(await api.drafts(), []);
  report.cancelled_before_edit = true;
  checkpoint(report, 'first.manual-draft');
  const sourceBefore = await fs.readFile(path.join(scenario.source, scenario.module));
  const session = await vscode.commands.executeCommand('rentgen.editSource', module.token, {title: 'Owned manual workbench draft'});
  assert.ok(session.id && session.file);
  await replace(vscode.window.activeTextEditor.document, scenario.edited, async () => {
    const dirty = await revision(api, 'snapshot', 'dirty', scenario.original_sha256);
    assert.deepEqual(dirty.reasons, ['editor_buffer_unsaved']);
    assert.equal(dirty.module_input_id,first.module_input_id);
    assert.equal(dirty.build_inputs_id,first.build_inputs_id);
    assert.equal(await compareInputs(api,dirty,scenario.snapshot,true,true),first.build_inputs_id);
    const proof=await checkedInputs(api,dirty,sourceBefore.length);
    assert.equal(proof.module_bytes,sourceBefore.length);
    report.verified_set_id=proof.source_set_id;
    await cancelMetadataByInput(api, scenario);
    report.metadata_pick_cancelled = true;
    checkpoint(report, 'first.restore-snapshot');
    await restoreAndUndo(api,session.file,0,sourceBefore,scenario.edited);
    report.snapshot_restore_undone=true;
    checkpoint(report, 'first.manual-draft');
  });
  const modified = await revision(api, 'snapshot', 'modified', scenario.original_sha256);
  assert.equal(modified.module_input_id,first.module_input_id);
  assert.equal(modified.build_inputs_id,first.build_inputs_id);
  const saved = await vscode.commands.executeCommand('rentgen.saveDraftEdit');
  assert.equal(saved.status, 'saved'); assert.equal(saved.receipt.revision, 1);
  assert.equal(saved.receipt.source_ref.snapshot.snapshot_id, scenario.snapshot.snapshot_id);
  assert.deepEqual(await fs.readFile(path.join(scenario.source, scenario.module)), sourceBefore);
  const manual = saved.receipt;
  assert.equal((await cli('draft-history', '--draft-id', manual.draft_id)).items.length, 1);
  report.manual_draft_saved = true;
  checkpoint(report, 'first.bsl');
  await api.refreshDrafts();
  let row = (await api.drafts()).find(item => item.receipt?.draft_id === manual.draft_id);
  assert.deepEqual(row.receipt, manual);
  const bsl = await vscode.commands.executeCommand('rentgen.bslCheck', row.token);
  report.bsl = await problems(api, manual, bsl);
  report.real_bsl = true; report.problems_exact_revision = true;
  checkpoint(report, 'first.cancel-bsl');
  const interrupted=await cancelSubmittedBsl(api,row.token,manual);
  report.bsl_cancel_requested = true;

  checkpoint(report, 'first.concurrent-edit');
  const stale = await vscode.commands.executeCommand('rentgen.editDraft', row.token);
  const staleDocument = vscode.window.activeTextEditor.document;
  const clean = await revision(api, 'draft', 'clean', sha(Buffer.from(scenario.edited)));
  descriptor(clean,scenario.ref);
  report.descriptor_identity = true;
  assert.equal(clean.revision, 1);
  assert.equal(clean.save_operation_id, manual.operation_id);
  assert.notEqual(clean.module_input_id,first.module_input_id);
  assert.deepEqual(clean.source_set,first.source_set);
  assert.notEqual(clean.build_inputs_id,first.build_inputs_id);
  assert.equal(await compareInputs(api,clean,scenario.snapshot,false,true),first.build_inputs_id);
  assert.equal((await checkedInputs(api,clean,Buffer.byteLength(scenario.edited))).source_set_id,report.verified_set_id);
  report.retained_inputs_checked=true;
  const dirtyDraft=scenario.edited + '// stale local edit\r\n';
  await replace(staleDocument,dirtyDraft,async()=>{
    checkpoint(report, 'first.restore-draft');
    await restoreAndUndo(api,stale.file,manual.revision,Buffer.from(scenario.edited),dirtyDraft);
    assert.equal((await cli('draft-history','--draft-id',manual.draft_id)).items.length,1);
    report.draft_restore_undone=true;
    checkpoint(report, 'first.concurrent-edit');
  });
  await fs.mkdir(path.join(root, 'first-editing'));
  await barrier(root, 'peer-editing', 'peer');
  const concurrent = await proposal(cli, root, scenario.ref, scenario.later, 'concurrent');
  const concurrentFile = path.join(root, 'concurrent-proposal.json'); await write(concurrentFile, concurrent);
  const concurrentReceipt = await cli('draft-save', '--draft-id', manual.draft_id, '--operation-id', randomUUID(),
    '--expected-revision', 1, '--snapshot', scenario.snapshot.snapshot_id, '--proposal-json', concurrentFile, '--title', manual.title);
  assert.equal(concurrentReceipt.revision, 2);
  await fs.mkdir(path.join(root, 'concurrent-saved'));
  await barrier(root, 'peer-refused', 'peer');
  const staleResult = await vscode.commands.executeCommand('rentgen.saveDraftEdit');
  assert.equal(staleResult.status, 'unresolved'); assert.equal(staleResult.error, 'DRAFT_CONFLICT');
  assert.equal((await cli('draft-history', '--draft-id', manual.draft_id)).items.length, 2);
  assert.equal(staleDocument.getText(), scenario.edited + '// stale local edit\r\n');
  const unresolved = await revision(api, 'draft', 'modified', sha(Buffer.from(scenario.edited)));
  assert.ok(unresolved.reasons.includes('save_outcome_unknown'));
  assert.equal(unresolved.module_input_id,clean.module_input_id);
  assert.equal(unresolved.build_inputs_id,clean.build_inputs_id);
  report.module_input_bound = true;
  report.revision_states = true;
  assert.equal((await vscode.commands.executeCommand('rentgen.editResult', stale.id)).status, 'unresolved');
  report.concurrent_cli = true; report.stale_refused = true;

  checkpoint(report, 'first.revocation');
  await api.refreshDrafts();
  row = (await api.drafts()).find(item => item.receipt?.draft_id === manual.draft_id);
  const revoked = await vscode.commands.executeCommand('rentgen.editDraft', row.token);
  const revokedDocument = vscode.window.activeTextEditor.document;
  const revokedText = scenario.later + '// revoked write must remain local\r\n';
  await replace(revokedDocument, revokedText);
  const membershipRevision = (await cli('membership-list')).revision;
  const access = await cli('membership-set', '--principal-json', path.join(root, 'principal.json'),
    '--permissions-json', path.join(root, 'read-admin-permissions.json'), '--operation-id', randomUUID(), '--expected-revision', membershipRevision);
  try {
    await assert.rejects(vscode.commands.executeCommand('rentgen.saveDraftEdit'), /PROJECT_FORBIDDEN/);
    assert.equal(revokedDocument.getText(), revokedText);
  } finally {
    await cli('membership-set', '--principal-json', path.join(root, 'principal.json'),
      '--permissions-json', path.join(root, 'owner-permissions.json'), '--operation-id', randomUUID(), '--expected-revision', access.revision);
  }
  assert.equal((await cli('draft-history', '--draft-id', manual.draft_id)).items.length, 2);
  assert.equal((await api.editSessions()).some(item => item.id === revoked.id), true);
  report.revoked_write_refused = true;

  // Explicit crash-stage fixture: actual journal intent + actual CLI commit.
  // Its receipt is deliberately never passed to a UI save presenter.
  checkpoint(report, 'first.unobserved-commit');
  const beforeReopen = api.workbenchIndexStats().hits;
  const crashModule = await moduleRow(api, scenario);
  await vscode.commands.executeCommand('rentgen.openSelection', crashModule.token);
  assert.equal(api.workbenchIndexStats().scans, 1);
  assert.ok(api.workbenchIndexStats().hits > beforeReopen);
  report.rust_reused = true;
  const crash = await vscode.commands.executeCommand('rentgen.editSource', crashModule.token, {title: 'Unobserved commit fixture'});
  const crashDocument = vscode.window.activeTextEditor.document;
  await replace(crashDocument, scenario.edited + '// durable intent commit unobserved\r\n');
  const folder = path.join(path.dirname(crash.file), 'attempts', '0000');
  await fs.mkdir(folder);
  await fs.copyFile(crash.file, path.join(folder, 'replacement.bsl'));
  await write(path.join(folder, 'source-ref.json'), scenario.ref);
  const prepared = (await cli('proposal-create', '--snapshot', scenario.snapshot.snapshot_id,
    '--source-ref-json', path.join(folder, 'source-ref.json'), '--replacement-file', path.join(folder, 'replacement.bsl'))).proposal;
  await write(path.join(folder, 'proposal.json'), prepared);
  const base = {project_id: config.project_id, draft_id: crash.draft_id, revision: 0,
    title: crash.title, source_ref: crash.source_ref, proposal_content_id: null};
  const intent = {operation_id: randomUUID(), base, content_id: prepared.content_id, sha256: prepared.replacement.raw_sha256};
  await write(path.join(folder, 'intent.json'), intent);
  const committed = await cli('draft-save', '--draft-id', crash.draft_id, '--operation-id', intent.operation_id,
    '--expected-revision', 0, '--snapshot', scenario.snapshot.snapshot_id, '--proposal-json', path.join(folder, 'proposal.json'), '--title', crash.title);
  assert.equal(committed.operation_id, intent.operation_id); assert.equal(committed.revision, 1);
  assert.equal((await cli('draft-history', '--draft-id', crash.draft_id)).items.length, 1);
  report.crash_stage_committed = true;
  checkpoint(report,'first.update-drafts');
  const updates=await prepareUpdates(cli,root,scenario);

  // Advance actual Core HEAD without refreshing the explicitly selected snapshot.
  checkpoint(report, 'first.advance-head');
  await fs.writeFile(path.join(scenario.source, scenario.module), scenario.later);
  await cli('capture', '--scanner', scenario.scanner);
  const newer = await cli('project-head');
  assert.notEqual(newer.snapshot.snapshot_id, scenario.snapshot.snapshot_id);
  checkpoint(report, 'first.persist-selection');
  await api.openDraft(manual);
  assert.deepEqual(api.selectedSnapshot(), scenario.snapshot);
  const persisted = api.workbenchSnapshot();
  assert.equal(persisted.selection.kind, 'draft');
  assert.equal(persisted.selection.draft_id, manual.draft_id); assert.equal(persisted.selection.revision, 1);
  report.snapshot_pinned_before_restart = true;
  checkpoint(report, 'first.handoff');
  await write(path.join(root, 'phase1-handoff.json'), {schema: 1, pid: process.pid, snapshot: scenario.snapshot,
    first_input_id:first.module_input_id, draft_input_id:clean.module_input_id,
    first_set_id:first.source_set.source_set_id, first_build_inputs_id:first.build_inputs_id,
    draft_build_inputs_id:clean.build_inputs_id,
    selection: persisted.selection, manual, updates, bsl_run_id: bsl.run_id, interrupted_bsl_id:interrupted,
    newer_head: newer, crash: {id: crash.id, draft_id: crash.draft_id, operation_id: intent.operation_id,
      proposal_content_id: prepared.content_id}, current_source_sha256: sha(Buffer.from(scenario.later))});
}

async function checkReadRecovery(api,config,scenario,expected,root,report,comparisons) {
  checkpoint(report,'restart.read-grant');
  const cli=cliFor(config);
  const head=await cli('project-head');
  await api.selectSnapshot(scenario.snapshot);
  await api.search('');
  const source=(await api.sources()).find(r=>r.ref?.relative_path===scenario.module && r.ref.layer_id==='base');
  assert.deepEqual(source.ref,scenario.ref);
  await vscode.commands.executeCommand('rentgen.openSelection',source.token);
  const sourceModel=vscode.window.activeTextEditor.document;
  const previous=sourceModel.uri;
  assert.deepEqual(api.revisionBinding(previous).ref,scenario.ref);
  assert.equal(sha(Buffer.from(sourceModel.getText())),scenario.original_sha256);
  await api.refreshDrafts();
  const draft=(await api.drafts()).find(r=>r.receipt?.draft_id===expected.manual.draft_id);
  const history=(await api.history(draft.token)).find(r=>r.receipt?.revision===expected.manual.revision);
  assert.deepEqual(history.receipt,expected.manual);
  const oldDraft=await api.draftDocument(expected.manual);
  const draftModel=await vscode.workspace.openTextDocument(oldDraft.uri);
  await vscode.window.showTextDocument(draftModel,{preview:false,viewColumn:vscode.ViewColumn.Active});
  const displayed=text=>text.replace(/\r\n/g,'\n');
  assert.equal(displayed(draftModel.getText()),displayed(oldDraft.text));
  assert.deepEqual(api.revisionBinding(draftModel.uri).receipt,expected.manual);
  const saved=api.workbenchSnapshot();
  assert.deepEqual(saved.selection,{kind:'source',ref:scenario.ref});
  const file=path.join(scenario.workspace,'owned-read-recovery.txt');
  await fs.writeFile(file,'initial\n',{flag:'wx'});
  const doc=await vscode.workspace.openTextDocument(vscode.Uri.file(file));
  const editor=await vscode.window.showTextDocument(doc,{preview:false,viewColumn:vscode.ViewColumn.Beside});
  assert.equal(await editor.edit(edit=>edit.insert(doc.positionAt(0),'local ')),true);
  const version=doc.version;
  const visible=model=>vscode.window.visibleTextEditors.some(view=>view.document===model);
  // Only observe models whose actual contents were verified by checkUpdates.
  const updates=comparisons.filter(model=>!model.isClosed);
  assert.ok(updates.length>0);
  const models=[sourceModel,draftModel,...updates];
  const withheld='Документ недоступен. После восстановления доступа откройте его заново.';
  for(const model of updates) {
    assert.equal(model.uri.scheme,'rentgen-bsl-update');
    assert.notEqual(model.getText(),withheld);
  }
  const layout=()=>{
    assert.equal(visible(sourceModel),false);
    assert.equal(visible(draftModel),true);
    for(const model of models) {
      assert.ok(vscode.workspace.textDocuments.includes(model));
      assert.ok(!model.isClosed && !model.isDirty);
    }
  };
  layout();
  const blocked=async()=>{
    for(const model of models) {
      assert.equal(model.getText(),withheld);
      assert.throws(()=>api.revisionBinding(model.uri),/UNKNOWN_VIEW_HANDLE/);
      const cached=await vscode.workspace.openTextDocument(model.uri);
      assert.equal(cached,model);
      assert.equal(cached.getText(),withheld);
    }
  };
  const intact=async()=>{
    assert.equal(vscode.window.activeTextEditor,editor);
    assert.equal(editor.document,doc);
    assert.equal(doc.version,version);
    assert.equal(doc.isDirty,true);
    assert.equal(doc.getText(),'local initial\n');
    assert.equal(await fs.readFile(file,'utf8'),'initial\n');
  };
  await intact();
  const peer = scenario.project_peer ? path.join(path.dirname(root), 'profile-b') : null;
  if (peer) {
    checkpoint(report,'restart.project-ready');
    await barrier(peer, 'project-open', 'project-peer');
    layout();
    await intact();
    report.second_window_ready = true;
  }
  const initial=await cli('membership-list');
  const admin={id:'fixture-admin:'+config.project_id,authority:'local_os'};
  const target=path.join(root,'reader-test-controller.json');
  await write(target,admin);
  const grant=await cli('membership-set','--principal-json',target,'--permissions-json',
    path.join(root,'read-admin-permissions.json'),'--operation-id',randomUUID(),'--expected-revision',initial.revision);
  assert.equal(grant.changed,true);
  assert.deepEqual(grant.target,admin);
  const change=async(mode,revision)=>{
    const id=randomUUID();
    const child=await execute(config.python,['-I','-B',path.join(__dirname,'fixture.py'),'--fixture-member',
      config.project_id,mode,String(revision),id],{windowsHide:true,timeout:30000,maxBuffer:16384,encoding:'utf8'});
    assert.equal(child.stderr,'');
    const receipt=JSON.parse(child.stdout);
    assert.equal(receipt.operation_id,id);
    assert.equal(receipt.revision,revision+1);
    assert.equal(receipt.changed,true);
    assert.deepEqual(receipt.actor,admin);
    assert.deepEqual(receipt.target,grant.actor);
    return receipt;
  };
  checkpoint(report,'restart.read-refusal');
  const removed=await change('revoke',grant.revision);
  let restored;
  try {
    assert.equal(removed.after,null);
    await assert.rejects(api.draftDocument(expected.manual),/PROJECT_FORBIDDEN/);
    // The content provider invalidates models asynchronously. Observe real
    // documents, including the background tab, before restoring membership.
    const until=Date.now()+5000;
    while (models.some(model=>model.getText()!==withheld) && Date.now()<until)
      await new Promise(resolve=>setTimeout(resolve,25));
    layout();
    assert.equal(sourceModel.getText(),withheld);
    report.fixture_source_redacted=true;
    assert.equal(draftModel.getText(),withheld);
    report.fixture_draft_redacted=true;
    for(const model of updates) assert.equal(model.getText(),withheld);
    report.fixture_bsl_update_redacted=true;
    assert.equal(api.ready,false);
    assert.equal(api.error,'PROJECT_FORBIDDEN');
    assert.equal(api.selectedSnapshot(),null);
    assert.deepEqual(await api.sources(),[]);
    assert.deepEqual(await api.drafts(),[]);
    assert.throws(()=>api.selectedSource(source.token),/UNKNOWN_VIEW_HANDLE/);
    for(const item of [draft,history])assert.throws(()=>api.selectedDraft(item.token),/UNKNOWN_VIEW_HANDLE/);
    for(const uri of [previous,oldDraft.uri])assert.throws(()=>api.revisionBinding(uri),/UNKNOWN_VIEW_HANDLE/);
    for(const name of ['reloadWorkbench','resetWorkbench'])
      await assert.rejects(vscode.commands.executeCommand('rentgen.'+name),/PROJECT_FORBIDDEN/);
    await blocked();
    await intact();
    report.fixture_read_revoked=true;
    if (peer) {
      checkpoint(report,'restart.project-blocked');
      await fs.mkdir(path.join(root, 'project-blocked'));
      await barrier(peer, 'project-reread', 'project-peer');
      assert.equal(api.error, 'PROJECT_FORBIDDEN');
      await assert.rejects(vscode.commands.executeCommand('rentgen.reloadWorkbench'), /PROJECT_FORBIDDEN/);
      layout();
      await blocked();
      await intact();
      report.first_project_still_blocked = true;
    }
  } finally {
    restored=await change('restore',removed.revision);
    await cli('membership-revoke','--principal-json',target,'--operation-id',randomUUID(),
      '--expected-revision',restored.revision);
  }
  checkpoint(report,'restart.read-recovery');
  for(const receipt of [removed,restored])
    assert.deepEqual(await cli('membership-receipt','--operation-id',receipt.operation_id),receipt);
  const final=await cli('membership-list');
  assert.equal(final.revision,initial.revision+4);
  assert.deepEqual(final.memberships,initial.memberships);
  assert.deepEqual(await cli('project-head'),head);
  await vscode.commands.executeCommand('rentgen.reloadWorkbench');
  assert.equal(api.ready,true);
  assert.equal(api.error,undefined);
  assert.deepEqual(api.workbenchSnapshot(),saved);
  await blocked();
  await intact();
  report.fixture_dirty_preserved=true;
  assert.equal(await doc.save(),true);
  assert.equal(await fs.readFile(file,'utf8'),'local initial\n');
  await vscode.commands.executeCommand('rentgen.reloadWorkbench');
  const opened=vscode.window.activeTextEditor.document;
  assert.deepEqual(api.workbenchSnapshot(),saved);
  assert.deepEqual(api.revisionBinding(opened.uri).ref,scenario.ref);
  assert.equal(sha(Buffer.from(opened.getText())),scenario.original_sha256);
  assert.notEqual(previous.authority,opened.uri.authority);
  const recovered=await api.draftDocument(expected.manual);
  assert.notEqual(recovered.uri.authority,oldDraft.uri.authority);
  assert.deepEqual(recovered.receipt,expected.manual);
  assert.equal(recovered.text,oldDraft.text);
  const freshDraft=await vscode.workspace.openTextDocument(recovered.uri);
  assert.equal(displayed(freshDraft.getText()),displayed(oldDraft.text));
  await blocked();
  assert.equal(vscode.window.activeTextEditor?.document,opened);
  report.fixture_stale_views_blocked=true;
  report.fixture_read_reopened=true;
  if (peer) {
    checkpoint(report,'restart.project-restored');
    await fs.mkdir(path.join(root, 'project-restored'));
    await barrier(peer, 'project-stable', 'project-peer');
    await blocked();
    assert.equal(vscode.window.activeTextEditor?.document, opened);
    assert.deepEqual(api.revisionBinding(opened.uri).ref, scenario.ref);
    assert.deepEqual(await cli('project-head'), head);
    report.both_projects_reopened = true;
  }
}

async function phaseTwo(api, config, scenario, root, report) {
  checkpoint(report, 'restart.handoff');
  const expected = await read(path.join(root, 'phase1-handoff.json'));
  const cli = cliFor(config);
  checkpoint(report, 'restart.process');
  assert.notEqual(process.pid, expected.pid);
  report.fresh_extension_host = true;
  // These values come from the extension's real workspaceState restoration.
  // The fixture's handoff file is only an assertion oracle, never state input.
  checkpoint(report, 'restart.snapshot');
  assert.deepEqual(api.selectedSnapshot(), expected.snapshot);
  checkpoint(report, 'restart.selection');
  assert.deepEqual(api.workbenchSnapshot().selection, expected.selection);
  checkpoint(report, 'restart.current-head');
  assert.deepEqual((await cli('project-head')).snapshot, expected.newer_head.snapshot);
  assert.notDeepEqual(api.selectedSnapshot(), expected.newer_head.snapshot);
  report.persisted_context_restored = true; report.pinned_snapshot_restored = true;
  checkpoint(report, 'restart.historical-draft');
  const historical = await api.draftDocument(expected.manual);
  const historicalDocument = await vscode.workspace.openTextDocument(historical.uri);
  assert.equal(historicalDocument.getText(), scenario.edited);
  await vscode.window.showTextDocument(historicalDocument, {preview:false});
  const previous = await revision(api, 'draft', 'read_only', sha(Buffer.from(scenario.edited)));
  descriptor(previous,scenario.ref);
  assert.equal(previous.revision, expected.manual.revision);
  assert.equal(previous.save_operation_id, expected.manual.operation_id);
  assert.equal(previous.module_input_id,expected.draft_input_id);
  assert.equal(previous.source_set.source_set_id,expected.first_set_id);
  assert.equal(previous.build_inputs_id,expected.draft_build_inputs_id);
  report.verified_set_id=(await checkedInputs(api,previous,Buffer.byteLength(scenario.edited))).source_set_id;
  const upstream=await compareInputs(api,previous,expected.newer_head.snapshot,false,true);
  report.retained_inputs={base:expected.first_build_inputs_id,draft:previous.build_inputs_id,upstream};
  assert.notEqual(previous.module_input_id,expected.first_input_id);
  report.module_input_reopened = true;
  report.revision_reopened = true;
  report.historical_draft_restored = true;
  checkpoint(report, 'restart.intent-recovery');
  const historyBefore = await cli('draft-history', '--draft-id', expected.crash.draft_id);
  assert.equal(historyBefore.items.length, 1);
  const recovered = await vscode.commands.executeCommand('rentgen.editResult', expected.crash.id);
  assert.equal(recovered.status, 'saved');
  assert.equal(recovered.operation_id, expected.crash.operation_id);
  assert.equal(recovered.receipt.proposal_content_id, expected.crash.proposal_content_id);
  assert.equal(recovered.receipt.revision, 1);
  checkpoint(report, 'restart.receipt-replay');
  const again = await vscode.commands.executeCommand('rentgen.editResult', expected.crash.id);
  assert.deepEqual(again, recovered);
  assert.deepEqual(await cli('draft-history', '--draft-id', expected.crash.draft_id), historyBefore);
  assert.deepEqual(await cli('draft-receipt', '--operation-id', expected.crash.operation_id), recovered.receipt);
  report.reconciled_unobserved_commit = true; report.inspect_did_not_repeat_save = true;
  checkpoint(report,'restart.interrupted-bsl');
  await interruptedBsl(api,expected.interrupted_bsl_id,expected.manual);
  report.bsl_unknown_reopened = true;
  checkpoint(report, 'restart.historical-bsl');
  const runsBefore = await api.bslRuns();
  const bsl = await vscode.commands.executeCommand('rentgen.bslResult', expected.bsl_run_id);
  report.bsl = await problems(api, expected.manual, bsl);
  assert.deepEqual(await api.bslRuns(), runsBefore);
  report.historical_bsl_bound = true;
  checkpoint(report, 'restart.source');
  assert.equal(sha(await fs.readFile(path.join(scenario.source, scenario.module))), expected.current_source_sha256);
  report.source_unchanged = true;
  // Reopen both modules in each snapshot after proving restoration.
  for (const [i, current] of [scenario, {...scenario, snapshot:expected.newer_head.snapshot,
    ref:{...scenario.ref, snapshot:expected.newer_head.snapshot, raw_sha256:expected.current_source_sha256}}].entries()) {
    await api.selectSnapshot(current.snapshot);
    checkpoint(report, 'restart.semantic');
    await semanticLookup(api, current, i, report);
    if (i) report.unlinked_delta = true;
    else report.unlinked_reopened = true;
    if (i) report.semantic_delta = true;
    else report.semantic_reopen = true;
    for (const layer of ['base','addon']) {
      const mod = await moduleRow(api, current, layer);
      if (layer === 'addon') {
        checkpoint(report, 'restart.compare');
        const uris = await vscode.commands.executeCommand('rentgen.compareModules', mod);
        assert.equal(uris.length, 2);
        for (const [index,expected] of [current.ref, mod.ref].entries()) {
          const document = vscode.workspace.textDocuments.find(doc => doc.uri.toString() === uris[index].toString());
          assert.equal(document.uri.scheme, 'rentgen-view');
          assert.equal(document.isDirty, false);
          assert.equal(sha(Buffer.from(document.getText())), expected.raw_sha256);
        }
        assert.deepEqual(api.workbenchSnapshot().selection.ref, current.ref);
      }
      await vscode.commands.executeCommand('rentgen.openSelection', mod.token);
      assert.equal(vscode.window.activeTextEditor.selection.active.line, i && layer === 'base' ? 0 : 1);
      assert.equal(sha(Buffer.from(vscode.window.activeTextEditor.document.getText())), mod.ref.raw_sha256);
      const currentModule = await revision(api,'snapshot','read_only',mod.ref.raw_sha256);
      descriptor(currentModule,mod.ref);
      const id=await compareInputs(api,currentModule,expected.newer_head.snapshot,i===1 || layer==='addon',i===1 || layer==='base');
      if (layer==='base') assert.equal(id,upstream);
      if (i===1) assert.equal(id,currentModule.build_inputs_id);
      else if (layer==='addon') {
        assert.notEqual(id,currentModule.build_inputs_id);
        report.retained_inputs.addon=currentModule.build_inputs_id;
        report.retained_inputs.addon_upstream=id;
      }
      if (layer === 'base') {
        if (mod.ref.snapshot.snapshot_id === scenario.snapshot.snapshot_id) {
          assert.equal(currentModule.module_input_id,expected.first_input_id);
          assert.equal(currentModule.build_inputs_id,expected.first_build_inputs_id);
        } else {
          assert.notEqual(currentModule.module_input_id,expected.first_input_id);
          assert.notEqual(currentModule.build_inputs_id,expected.first_build_inputs_id);
        }
      }
    }
    assert.equal(api.workbenchIndexStats().scans, 2 + i);
  }
  assert.ok(api.workbenchIndexStats().hits >= 1);
  report.source_batch_compare = true;
  report.retained_inputs_reopened=true;
  report.descriptor_reopened = true;
  report.text_index = true;
  report.rust_delta = true;
  checkpoint(report,'restart.edt');
  const groups = await api.metadataSearch('EdtProducts');
  assert.equal(groups.length,1);
  const index = api.metadataIndexStats();
  assert.equal(index.scanned, 0);
  assert.equal(index.reused, 5);
  assert.deepEqual(index.partial, []);
  report.metadata_index = true;
  const objects = await api.metadataChildren(groups[0].token);
  assert.equal(objects.length,1);
  assert.equal(objects[0].object.source_ref.layer_id,'edt');
  const children = await api.metadataChildren(objects[0].token);
  const form = children.find(row=>row.kind==='metadata-edt-form');
  assert.ok(form);
  const handlers = await api.metadataChildren(form.token);
  assert.deepEqual(handlers.map(row=>row.handler),['CodeChanged']);
  const item = handlers[0];
  assert.equal(item.ref.layer_id,'edt');
  assert.equal(item.ref.relative_path,'Catalogs/EdtProducts/Forms/Item/Module.bsl');
  await vscode.commands.executeCommand('rentgen.openSelection',item.token);
  assert.equal(vscode.window.activeTextEditor.selection.active.line,2);
  assert.equal(sha(Buffer.from(vscode.window.activeTextEditor.document.getText())),item.ref.raw_sha256);
  descriptor(await revision(api,'snapshot','read_only',item.ref.raw_sha256),item.ref);
  report.edt_identity = true;
  report.edt_navigation = true;
  checkpoint(report,'restart.bsl-updates');
  const comparisons=await checkUpdates(api,cli,scenario,expected,report);
  await checkReadRecovery(api,config,scenario,expected,root,report,comparisons);
}

exports.run = async () => {
  assert.equal(process.platform, 'win32');
  const root = process.env.RENTGEN_EDITOR_PROFILE;
  const phase = process.env.RENTGEN_WORKBENCH_PHASE;
  assert.ok(root && ['first', 'peer', 'restart', 'project-peer'].includes(phase));
  const config = await read(path.join(root, 'profile.json'));
  const scenario = await read(path.join(root, 'scenario.json'));
  const launch = await read(process.env.RENTGEN_WORKBENCH_LAUNCH);
  const report = {schema: 1, accepted: false, phase, runtime: 'actual_windows_electron_extension_host',
    process_id: process.pid, editor_api_version: vscode.version, app_name: vscode.env.appName,
    scope: 'automated real editor API execution; no human GUI/accessibility acceptance',
    fault_model: 'durable_intent_commit_unobserved', model_calls: 0, live_1c_apply: false};
  try {
    checkpoint(report, 'environment');
    assert.equal(vscode.version, launch.editor_api_version);
    assert.equal(vscode.workspace.isTrusted, true);
    assert.equal(vscode.workspace.workspaceFolders.length, 1);
    assert.equal(editorPath(vscode.workspace.workspaceFolders[0].uri.fsPath), editorPath(scenario.workspace));
    const extension = vscode.extensions.getExtension(launch.companion_id);
    assert.equal(extension?.packageJSON.version, launch.companion_version);
    assert.equal(editorPath(extension.extensionPath), editorPath(launch.extension_path));
    checkpoint(report, 'activation');
    const api = await extension.activate();
    assert.equal(api.ready, true); assert.equal(api.projectId, config.project_id);
    checkpoint(report, 'initial-inventories');
    for (const name of ['repairRuns', 'platformRuns', 'testRuns']) assert.deepEqual(await api[name](), []);
    if (phase === 'first') await phaseOne(api, config, scenario, root, report);
    else if (phase === 'peer') await peerWindow(api, scenario, root, report);
    else if (phase === 'project-peer') {
      assert.equal(launch.project_peer, true);
      await projectWindow(api, config, scenario, root, report);
    } else {
      assert.equal(scenario.project_peer === true, launch.project_peer === true);
      await phaseTwo(api, config, scenario, root, report);
      if (launch.batch_inventory === true) {
        checkpoint(report, 'restart.batch-open');
        await require('./batch.cjs').observe(vscode, extension, path.dirname(root), config,
          name => checkpoint(report, name));
      }
    }
    checkpoint(report, 'final-inventories');
    for (const name of ['repairRuns', 'platformRuns', 'testRuns']) assert.deepEqual(await api[name](), []);
    checkpoint(report, 'complete');
    report.accepted = true;
  } catch (error) {
    report.error = failure(error);
    throw error;
  } finally {
    await write(path.join(root, 'phase-' + phase + '.json'), report);
  }
};
