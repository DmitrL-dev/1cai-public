'use strict';
const moduleEntryMs=Date.now(), moduleStart=process.hrtime.bigint();
const moduleClock=()=>Number((process.hrtime.bigint()-moduleStart)/1000n);
const {NATIVE_CORE_VERSIONS,REPAIR_CORE_VERSIONS}=require('./lib/core-versions.cjs');
const vscode = require('vscode');
const fs = require('node:fs/promises');
const path = require('node:path');
const { createClient, profileConfig } = require('./lib/core.cjs');
const { createRunner } = require('./lib/process.cjs');
const {loadIndex} = require('./lib/rust-index.cjs');
const {createRevisionUI} = require('./lib/revision-ui.cjs');
const {createBslUpdate} = require('./lib/bsl-update.cjs');
const {createGitBase} = require('./lib/git-base.cjs');
const { createViews } = require('./lib/views.cjs');
const { createRepairService } = require('./lib/repair.cjs');
const { createRepairUI } = require('./lib/repair-ui.cjs');
const { createPlatformService } = require('./lib/platform.cjs');
const { createPlatformUI } = require('./lib/platform-ui.cjs');
const { createEditService } = require('./lib/edit.cjs');
const { createEditUI } = require('./lib/edit-ui.cjs');
const {createBslService}=require('./lib/bsl.cjs');
const {createBslUI}=require('./lib/bsl-ui.cjs');
const {createTestService}=require('./lib/testing.cjs');
const {createTestsUI}=require('./lib/tests-ui.cjs');
const {createOwnerBootstrap}=require('./lib/owner-bootstrap.cjs');
const {createWorkbenchState}=require('./lib/workbench-state.cjs');
const {navigationStorage}=require('./lib/navigation-storage.cjs');
const {createMetadataView}=require('./lib/metadata-view.cjs');
const {createBslProblems}=require('./lib/bsl-problems.cjs');
// Captured at module load: an explicit D10 selection cannot downgrade to local spawn.
const selectedOwnerMode=process.env.RENTGEN_D10_OWNER_MODE;
const coldOwnerBootstrap=selectedOwnerMode===undefined?null:createOwnerBootstrap();
const importsUs=moduleClock();

exports.activate = async context => {
  const activateUs=moduleClock();
  const initialSubscriptions = context.subscriptions.length;
  await vscode.commands.executeCommand('setContext', 'rentgen.ready', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.profileLoaded', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.metadataAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.semanticAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.attachmentAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.attachmentReturnAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.attachmentEditAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.sourceBatchAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.revisionAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.retainedInputsAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.verifyInputsAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.breakpointReplayAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.bslUpdateAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.bslResolutionAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.gitBaseAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.gitPlanAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.gitReturnAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.repairAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.repairRunning', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.platformAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.platformRunning', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.editAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.bslAvailable', false);
  await vscode.commands.executeCommand('setContext', 'rentgen.bslRunning', false);
  if (coldOwnerBootstrap) {
    await vscode.commands.executeCommand('setContext', 'rentgen.testsAvailable', false);
    await vscode.commands.executeCommand('setContext', 'rentgen.testQualifyAvailable', false);
    const refusal = error => Object.freeze({ready:false, error, owner:coldOwnerBootstrap.snapshot()});
    if (selectedOwnerMode !== 'cold-ready') return refusal('OWNER_MODE_INVALID');
    try {
      // No real owner transport has been admitted. The initializer remains
      // denied even if a constructed binding were substituted into this seam.
      await coldOwnerBootstrap.activate(context, () => {throw new Error('OWNER_TRANSPORT_NOT_ADMITTED');});
    } catch (error) {return refusal(error.message);}
    return refusal('OWNER_RUNTIME_ADMISSION_REQUIRED');
  }
  if (!vscode.workspace.isTrusted) return Object.freeze({ready: false, error: 'TRUST_REQUIRED'});
  const root = process.env.RENTGEN_EDITOR_PROFILE;
  if (!root) return Object.freeze({ready: false, error: 'EDITOR_PROFILE_REQUIRED'});
  const contextsUs=moduleClock();
  let runner;
  try {
    if (process.platform !== 'win32' || !path.isAbsolute(root)) throw new Error('WINDOWS_PROFILE_REQUIRED');
    const file = await fs.open(path.join(root, 'profile.json'), 'r');
    let config;
    try {
      if ((await file.stat()).size > 65536) throw new Error('INVALID_EDITOR_PROFILE');
      const bytes = Buffer.alloc(65537);
      const read = await file.read(bytes, 0, bytes.length, 0);
      if (read.bytesRead > 65536) throw new Error('INVALID_EDITOR_PROFILE');
      config = profileConfig(JSON.parse(new TextDecoder('utf-8', {fatal: true}).decode(bytes.subarray(0, read.bytesRead))));
    } finally { await file.close(); }
    runner = createRunner(); context.subscriptions.push(runner);
    const gitRunner = config.semantic?.git_base ? createRunner({timeout:185000}) : null;
    if (gitRunner) context.subscriptions.push(gitRunner);
    const client = createClient(config, {execute:(command,args)=>
      (gitRunner && args[3]==='snapshot-git-base' ? gitRunner : runner).execute(command,args),
      trusted: () => vscode.workspace.isTrusted});
    context.subscriptions.push(client);
    const profileUs=moduleClock();
    const rustIndex = config.workbench_wasm_sha256 ?
      await loadIndex(root, config.workbench_wasm_sha256, config.workbench_observations_sha256, config.workbench_debug) : null;
    const wasmUs=moduleClock();
    const storage = config.workbench_navigation ?
      navigationStorage(vscode, root, rustIndex, context.workspaceState) : context.workspaceState;
    const workbench = createWorkbenchState(storage, config);
    let revisionUI;
    const views = createViews(vscode, client, context, {workbench, rustIndex, trusted:()=>vscode.workspace.isTrusted,
      layoutTrial:config.workbench_navigation==='durable-v1' && process.env.RENTGEN_SHELL_TRIAL,
      projectId:config.project_id,editRevision:()=>revisionUI?.editRevision()});
    const [metadataProbe,testProbe]=await Promise.allSettled([
      client.navigationCapability(),client.testQualifyCapability()
    ]);
    const navigation=metadataProbe.status==='fulfilled'?metadataProbe.value:{supported:false};
    const navigationReason=metadataProbe.status==='rejected'?metadataProbe.reason.message:'';
    const qualifyAvailable=testProbe.status==='fulfilled' && testProbe.value.supported;
    const metadata = createMetadataView(vscode, client, views, context, {
      enabled:navigation.supported, reason:navigationReason, trusted:()=>vscode.workspace.isTrusted, rustIndex});
    const problems = createBslProblems(vscode, {trusted:()=>vscode.workspace.isTrusted, readDraft:views.draftDocument});
    context.subscriptions.push(problems, views.onDidChangeContext(()=>problems.clear('stale')));
    context.subscriptions.push(vscode.workspace.onDidChangeTextDocument(event => {
      if (event.document.uri.scheme === 'file' && event.contentChanges.length) problems.clear('stale');
    }));
    context.subscriptions.push(vscode.workspace.onDidCloseTextDocument(document => {
      if (document.uri.scheme === 'rentgen-view') problems.clear('closed');
    }));
    const repairAvailable = REPAIR_CORE_VERSIONS.includes(config.core_version);
    const nativeAvailable = NATIVE_CORE_VERSIONS.includes(config.core_version);
    const repair = createRepairUI(vscode, createRepairService({root,extensionRoot:context.extensionPath,config,client,trusted:()=>vscode.workspace.isTrusted}),views,context,repairAvailable);
    const editService=createEditService({root,config,client,trusted:()=>vscode.workspace.isTrusted});
    const edit=createEditUI(vscode,editService,views,context,repairAvailable);
    revisionUI=createRevisionUI(vscode,context,{config,views,edit:editService,client,rustIndex});
    const {revisionStatus,compareRetainedInputs,verifyRetainedInputs,compareBreakpoints}=revisionUI;
    const gitBase=createGitBase(vscode,context,{config,views,client,rustIndex});
    const bslUpdateAvailable=createBslUpdate(vscode,context,{config,views,client,rustIndex,gitBase});
    let bslRunner;
    const bslClient=createClient(config,{trusted:()=>vscode.workspace.isTrusted,execute:async(command,args)=>{
      const owned=createRunner({timeout:args[3]==='proposal-check'?180000:30000});bslRunner=owned;
      try{return await owned.execute(command,args);}finally{owned.dispose();if(bslRunner===owned)bslRunner=null;}
    }});
    context.subscriptions.push(bslClient);
    const bsl=createBslUI(vscode,createBslService({root,config,rustIndex,client:bslClient,trusted:()=>vscode.workspace.isTrusted,cancel:()=>bslRunner?.dispose()}),views,context,nativeAvailable,{problems});
    let testRunner;
    const testClient=createClient(config,{trusted:()=>vscode.workspace.isTrusted,execute:async(command,args)=>{
      const owned=createRunner({timeout:args[3]==='proposal-test'?1000000:30000});testRunner=owned;
      try{return await owned.execute(command,args);}finally{owned.dispose();if(testRunner===owned)testRunner=null;}
    }});
    context.subscriptions.push(testClient);
    const tests=createTestsUI(vscode,createTestService({root,config,rustIndex,client:testClient,trusted:()=>vscode.workspace.isTrusted,cancel:()=>testRunner?.dispose()}),views,context,nativeAvailable,{qualifyAvailable});
    let nativeRunner;
    const nativeClient = createClient(config,{trusted:()=>vscode.workspace.isTrusted,execute:async(command,args)=>{
      const owned = createRunner({timeout:args[3]==='proposal-platform-check'?660000:
        args[3]==='proposal-platform-result' && args.includes('--verify-draft-id')?100000:30000});
      nativeRunner = owned;
      try {return await owned.execute(command,args);} finally {owned.dispose();if(nativeRunner===owned) nativeRunner=null;}
    }});
    context.subscriptions.push(nativeClient);
    const platform = createPlatformUI(vscode,createPlatformService({root,config,rustIndex,client:nativeClient,
      trusted:()=>vscode.workspace.isTrusted,cancel:()=>nativeRunner?.dispose()}),views,context,nativeAvailable);
    await vscode.commands.executeCommand('setContext','rentgen.metadataAvailable',navigation.supported);
    await vscode.commands.executeCommand('setContext','rentgen.semanticAvailable',client.semanticAvailable);
    await vscode.commands.executeCommand('setContext','rentgen.attachmentAvailable',!!rustIndex?.attachment);
    await vscode.commands.executeCommand('setContext','rentgen.attachmentReturnAvailable',!!rustIndex?.attachment && !!rustIndex?.attachmentReturn);
    await vscode.commands.executeCommand('setContext','rentgen.attachmentEditAvailable',repairAvailable && !!rustIndex?.attachmentEdit);
    await vscode.commands.executeCommand('setContext','rentgen.sourceBatchAvailable',client.sourceBatchAvailable);
    await vscode.commands.executeCommand('setContext','rentgen.revisionAvailable',!!rustIndex?.compareRevision);
    await vscode.commands.executeCommand('setContext','rentgen.retainedInputsAvailable',
      !!rustIndex?.compareRetainedInputs && !!(config.semantic?.module_source || config.semantic?.module_identity));
    await vscode.commands.executeCommand('setContext','rentgen.verifyInputsAvailable',
      !!rustIndex?.verifyRetainedInputs && !!config.semantic?.module_identity);
    await vscode.commands.executeCommand('setContext','rentgen.breakpointReplayAvailable',
      !!rustIndex?.compareBreakpoints && !!config.workbench_debug);
    await vscode.commands.executeCommand('setContext','rentgen.bslUpdateAvailable',bslUpdateAvailable);
    await vscode.commands.executeCommand('setContext','rentgen.gitBaseAvailable',!!gitBase);
    await vscode.commands.executeCommand('setContext','rentgen.gitPlanAvailable',!!gitBase && !!rustIndex?.correlateGitFiles);
    await vscode.commands.executeCommand('setContext','rentgen.gitReturnAvailable',!!gitBase && !!rustIndex?.correlateGitFiles && !!rustIndex?.navigateGitFiles);
    await vscode.commands.executeCommand('setContext','rentgen.bslResolutionAvailable',
      bslUpdateAvailable && !!rustIndex?.resolveBslUpdate);
    await vscode.commands.executeCommand('setContext','rentgen.repairAvailable',repairAvailable);
    await vscode.commands.executeCommand('setContext','rentgen.platformAvailable',nativeAvailable);
    await vscode.commands.executeCommand('setContext','rentgen.editAvailable',repairAvailable);
    await vscode.commands.executeCommand('setContext','rentgen.bslAvailable',nativeAvailable);
    await vscode.commands.executeCommand('setContext','rentgen.testsAvailable',nativeAvailable);
    await vscode.commands.executeCommand('setContext','rentgen.testQualifyAvailable',qualifyAvailable);
    // Complete capability reads and UI setup before asking the shell for the
    // saved editor. Do not leave more CLI round trips after focus confirmation.
    await vscode.commands.executeCommand('setContext','rentgen.profileLoaded',true);
    const servicesUs=moduleClock();
    try {await views.initialize();}
    catch (error) {
      // Keep explicit recovery available. Never replace an unavailable pin with HEAD.
      void vscode.window.showErrorMessage('Рентген: сохранённый рабочий контекст не открыт. ' + error.message + '. Для явного выбора последнего снимка используйте «Сбросить рабочий контекст».');
    }
    const restoreUs=moduleClock();
    await vscode.commands.executeCommand('setContext','rentgen.ready', views.workbenchError() === undefined);
    const readyUs=moduleClock();
    return Object.freeze({
      // Local, read-only milestones. No paths, document contents or telemetry transport.
      activationClock:Object.freeze({entry_ms:moduleEntryMs,marks_us:Object.freeze([
        importsUs,activateUs,contextsUs,profileUs,wasmUs,servicesUs,restoreUs,readyUs])}),
      get ready() {return views.workbenchError() === undefined;},
      get error() {return views.workbenchError();},
      workbenchIndexStats: () => rustIndex?.stats(), revisionStatus,compareRetainedInputs,verifyRetainedInputs,compareBreakpoints,
      navigationStorage:config.workbench_navigation ?? 'workspaceState',
      projectId: config.project_id, ...views, navigationAvailable:navigation.supported,
      metadataRoots:metadata.roots, metadataChildren:metadata.children, metadataSearch:metadata.search,
      metadataIndexStats:metadata.indexStats,
      repairRuns:repair.runs,platformRuns:platform.runs,editSessions:edit.sessions,bslRuns:bsl.runs,
      activeBslRun:bsl.activeRun,bslStatus:bsl.status,testRuns:tests.runs,testQualifyAvailable:qualifyAvailable});
  } catch (error) {
    for (const subscription of context.subscriptions.splice(initialSubscriptions).reverse()) subscription.dispose();
    await vscode.commands.executeCommand('setContext','rentgen.profileLoaded',false);
    void vscode.window.showErrorMessage('Рентген: не удалось открыть профиль. ' + error.message);
    return Object.freeze({ready: false, error: error.message});
  }
};
