'use strict';
// One private review of the owned Delivery fixture. No project, report,
// tool name or executable is selected through the workspace or command API.
const {createHash, randomUUID} = require('node:crypto');
const fs = require('node:fs/promises');
const net = require('node:net');
const path = require('node:path');
const {isDeepStrictEqual: same} = require('node:util');
const {sourceRef, sourceText} = require('./core.cjs');
const {loadIndex} = require('./rust-index.cjs');

const INVALID = 'INVALID_OWNED_RESPONSE', LOST = 'OWNED_CORE_UNAVAILABLE';
const STALE = 'OWNED_VIEW_CHANGED', PROFILE = 'INVALID_OWNED_PROFILE';
const DENIED = 'PROJECT_FORBIDDEN', ORDER = 'OWNED_REVIEW_ORDER';
const AVAILABLE = 'rentgen.ownedReviewAvailable';
const HIDDEN = 'Документ недоступен. После восстановления доступа откройте его заново.';
const PROJECT = '11111111-1111-4111-8111-111111111111';
const CALLER = 'dce01a94772589fd05fa57ade1768d5eb3f47e94384ee43e097d4a1c5c76c420';
const HASH = value => typeof value === 'string' && /^[a-f0-9]{64}$/.test(value);
const sha = text => createHash('sha256').update(text).digest('hex');
const fields = (value,...keys) => value && same(Object.keys(value).sort(),keys.sort());
function check(ok,code=INVALID) { if (!ok) throw new Error(code); }

function workspaceError(workspace) {
  if (workspace.isTrusted!==true) return 'TRUST_REQUIRED';
  const folders=workspace.workspaceFolders;
  if (workspace.workspaceFile!==undefined ||
      (folders!==undefined && (!Array.isArray(folders) || folders.length))) return PROFILE;
}

function reportDigest(report) {
  return sha(JSON.stringify(report,(_key,value) => {
    if (!value || typeof value !== 'object' || Array.isArray(value)) return value;
    return Object.fromEntries(Object.keys(value).sort().map(key=>[key,value[key]]));
  }));
}

async function privateProfile(root,hash) {
  check(process.platform==='linux' && process.arch==='x64' && HASH(hash) &&
    typeof root==='string' && path.isAbsolute(root) && await fs.realpath(root)===root,PROFILE);
  const owner=process.getuid(), dir=await fs.lstat(root);
  check(dir.isDirectory() && dir.uid===owner && (dir.mode & 0o7777)===0o700,PROFILE);
  const file=path.join(root,'core.sock');
  // Linux sockaddr_un.sun_path includes the terminating NUL.
  check(Buffer.byteLength(file)<108,PROFILE);
  const socket=await fs.lstat(file).catch(()=>null);
  check(socket,LOST);
  check(socket.isSocket() && socket.uid===owner,PROFILE);
  const wasm=await fs.lstat(path.join(root,'workbench.wasm'));
  check(wasm.isFile() && wasm.uid===owner && wasm.nlink===1,PROFILE);
  const index=await loadIndex(root,hash);
  check(index.ownedReview && index.attachment && index.attachmentReturn,PROFILE);
  return {file,index,project:PROJECT,async verify() {
    const peer=await fs.lstat(file);
    check(peer.ino===socket.ino && peer.dev===socket.dev && peer.isSocket() && peer.uid===socket.uid,LOST);
  }};
}

// Only drive-letter case may differ between a file URI and a native path.
function drivePath(value) {
  check(typeof value==='string' && /^[a-zA-Z]:\\/.test(value),PROFILE);
  return value[0].toUpperCase()+value.slice(1);
}

async function windowsFiles(root) {
  const dir=await fs.lstat(root,{bigint:true});
  check(dir.isDirectory() && drivePath(await fs.realpath(root))===root,PROFILE);
  const entries=await fs.opendir(root);
  try {
    check((await entries.read())?.name==='workbench.wasm' && await entries.read()===null,PROFILE);
  } finally { await entries.close(); }
  const file=path.join(root,'workbench.wasm');
  const wasm=await fs.lstat(file,{bigint:true});
  check(wasm.isFile() && wasm.nlink===1n && drivePath(await fs.realpath(file))===file,PROFILE);
  return [dir.dev,dir.ino,wasm.dev,wasm.ino,wasm.size,wasm.mtimeNs];
}

async function windowsProfile(vscode,context,settings) {
  check(process.platform==='win32' && process.arch==='x64' && vscode.env.uiKind===vscode.UIKind.Desktop &&
    vscode.env.remoteName===undefined && context.extensionMode===vscode.ExtensionMode.Production &&
    context.extension.id==='rentgen.project-companion' && context.extensionUri.scheme==='file' &&
    !context.extensionUri.authority && drivePath(context.extensionUri.fsPath)===drivePath(path.dirname(__dirname)) &&
    drivePath(context.extensionPath)===drivePath(path.dirname(__dirname)),PROFILE);
  check(fields(settings,'root','wasmSha256','project','pipe','reportSha256'),PROFILE);
  const {wasmSha256,project,pipe,reportSha256}=settings;
  check(HASH(wasmSha256) && HASH(pipe) && HASH(reportSha256) && typeof project==='string' && project!==PROJECT &&
    /^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/.test(project),PROFILE);
  const root=drivePath(settings.root);
  check(root.slice(3).split('\\').every(part=>part && !/[<>:"/|?*\p{Cc}\p{Cf}\p{Cs}]|[ .]$/u.test(part)),PROFILE);
  const identity=await windowsFiles(root);
  const index=await loadIndex(root,wasmSha256,undefined,undefined,{ownedWindows:true});
  check(index.ownedReview && index.attachment && index.attachmentReturn,PROFILE);
  // The supervisor creates the single local pipe with its DACL before launch
  // and checks job membership. The random suffix is never an endpoint path.
  return {file:'\\\\.\\pipe\\rentgen-owned-'+pipe,index,project,reportSha256,async verify() {
    check(same(await windowsFiles(root),identity),PROFILE);
  }};
}

// Only one request may be outstanding. A deadline covers the whole frame,
// including a peer that sends one byte just before each idle timeout.
function connect(file,blocked) {
  const socket=net.createConnection({path:file});
  let pending, closed=false, finalFrame=false;
  function close(code=LOST) {
    if (closed) return;
    closed=true;
    clearTimeout(pending?.timer);
    pending?.reject(new Error(code));
    pending=undefined;
    try { blocked(code); } finally { socket.destroy(); }
  }
  function wait(ms) {
    return new Promise((resolve,reject)=>{
      pending={resolve,reject,timer:setTimeout(()=>close(),ms)};
    });
  }
  function accept(value) {
    clearTimeout(pending.timer);
    pending.resolve(value);
    pending=undefined;
  }
  const ready=wait(5000);
  socket.once('connect',()=>{if (!closed) accept();});
  socket.on('error',()=>close());
  socket.on('close',()=>{if (!finalFrame) close();});
  socket.on('end',()=>{if (!finalFrame) close();});
  socket.on('data',chunk=>{
    const frame=pending;
    if (!frame?.bytes) return close(INVALID);
    const end=chunk.indexOf(10), count=end<0 ? chunk.length : end;
    if ((end>=0 && end!==chunk.length-1) || frame.size+count>frame.bytes.length) return close(INVALID);
    frame.size+=chunk.copy(frame.bytes,frame.size,0,count);
    if (end<0) return;
    try {
      const text=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(frame.bytes.subarray(0,frame.size));
      const reply=JSON.parse(text);
      // The private peer sends compact UTF-8 JSON. Reject duplicate fields too.
      check(JSON.stringify(reply)===text);
      finalFrame=frame.final;
      accept(reply);
    } catch { close(INVALID); }
  });
  return {ready,close,request(operation) {
    check(!closed && !pending,LOST);
    const reply=wait(15000);
    pending.final=operation==='reopen';
    pending.bytes=Buffer.alloc(65536);
    pending.size=0;
    socket.write(operation+'\n');
    return reply;
  }};
}

function endpoints(range) {
  const point=({line,character})=>({line,character});
  return {anchor:point(range.anchor),active:point(range.active)};
}
function selection(editor) {
  check(editor.selections.length===1,STALE);
  return endpoints(editor.selection);
}

function register(vscode,context,{index,project,reportSha256},channel,session,live) {
  const {workspace,window,ViewColumn}=vscode;
  const add=entry=>context.subscriptions.push(entry);
  function view(scheme,name,column) {
    const uri=vscode.Uri.from({scheme,authority:randomUUID(),path:'/'+name});
    const events=new vscode.EventEmitter();
    const item={uri,column};
    const matches=u=>u.scheme===scheme && u.authority===uri.authority && u.path===uri.path && !u.query && !u.fragment;
    function conceal(doc) {
      if (!session.error || !matches(doc.uri) || doc.isDirty || doc.isClosed || doc.getText()===HIDDEN) return;
      events.fire(doc.uri);
    }
    add(events);
    add(workspace.registerTextDocumentContentProvider(scheme,{
      onDidChange:events.event,
      provideTextDocumentContent(u) {
        check(matches(u),'UNKNOWN_VIEW_HANDLE');
        if (session.error) return HIDDEN;
        live();
        // Never serve a cached source or report to another open request.
        check(typeof item.text==='string','UNKNOWN_VIEW_HANDLE');
        const text=item.text;
        item.text=undefined;
        return text;
      }
    }));
    // An old provider reply can appear after refusal. A dirty document may
    // become clean later. Neither case should reveal the previous text.
    add(workspace.onDidOpenTextDocument(conceal));
    add(workspace.onDidChangeTextDocument(({document})=>conceal(document)));
    add(workspace.onDidCloseTextDocument(doc=>{
      if (doc.isClosed && matches(doc.uri)) channel.close(STALE);
    }));
    item.invalidate=()=>{
      item.text=item.doc=item.editor=undefined;
      for (const doc of workspace.textDocuments) conceal(doc);
    };
    return item;
  }
  const source=view('rentgen-owned-source','Module.bsl',ViewColumn.One);
  const review=view('rentgen-owned-review','Zword.txt',ViewColumn.Two);
  let binding,original,highlight,stage=0,busy=false;
  session.conceal=()=>{
    binding=original=highlight=undefined;
    source.invalidate();
    review.invalidate();
  };

  function verify(item) {
    live();
    const {editor,doc}=item;
    check(editor && editor.document===doc && !doc.isDirty && !doc.isClosed && doc.version===item.version &&
      editor.viewColumn===item.column && window.visibleTextEditors.includes(editor) &&
      sha(doc.getText())===item.digest,STALE);
  }
  function checkPosition(expected,active) {
    verify(source);
    if (review.doc) verify(review);
    check(window.activeTextEditor===active.editor && same(selection(source.editor),expected),STALE);
  }
  function select({anchor,active}) {
    const range=new vscode.Selection(anchor.line,anchor.character,active.line,active.character);
    source.editor.selection=range;
    source.editor.revealRange(range);
  }
  // Keep focus and the selected source stable even across a switch away
  // and back while Core reauthorizes the two snapshots.
  async function request(operation,expected) {
    live();
    const active=window.activeTextEditor;
    const changed=window.onDidChangeActiveTextEditor(now=>{if (now!==active) channel.close(STALE);});
    const moved=window.onDidChangeTextEditorSelection(event=>{
      if (expected && event.textEditor===source.editor &&
          (event.selections.length!==1 || !same(endpoints(event.selections[0]),expected))) channel.close(STALE);
    });
    try {
      const reply=await channel.request(operation);
      live();
      check(active===window.activeTextEditor,STALE);
      return reply;
    } finally { moved.dispose(); changed.dispose(); }
  }
  async function show(item,text) {
    live();
    const prior=window.activeTextEditor;
    let switched=false;
    const changed=window.onDidChangeActiveTextEditor(next=>{
      if (next?.document===item.doc && item.doc) switched=true;
      else if (switched || (next && next!==prior)) channel.close(STALE);
    });
    try {
      if (text!==undefined) {
        item.text=text;
        item.digest=sha(text);
        const doc=await workspace.openTextDocument(item.uri);
        live();
        check(doc.uri.toString()===item.uri.toString() && !doc.isClosed && !doc.isDirty &&
          sha(doc.getText())===item.digest && window.activeTextEditor===prior,STALE);
        item.doc=doc;
        item.version=doc.version;
      }
      const editor=await window.showTextDocument(item.doc,{viewColumn:item.column,preview:false,preserveFocus:false});
      live();
      // The show RPC can resolve before the active editor event reaches this host.
      const until=Date.now()+2500;
      while (!session.error && (window.activeTextEditor!==editor || editor.viewColumn!==item.column ||
          !window.visibleTextEditors.includes(editor)) && Date.now()<until)
        await new Promise(resolve=>setTimeout(resolve,20));
      live();
      check(!item.editor || item.editor===editor,STALE);
      item.editor=editor;
      verify(item);
      check(window.activeTextEditor===editor,STALE);
    } finally { changed.dispose(); }
  }
  async function openSource() {
    const opened=await request('source');
    live();
    check(fields(opened,'source','ref','pins') && fields(opened.pins,'previous_snapshot','review_id','report_sha256'));
    const ref=sourceRef(opened.ref,project), pins=opened.pins;
    check(reportSha256===undefined || pins.report_sha256===reportSha256);
    check(same(ref,opened.ref) && ref.layer_id==='base' && ref.relative_path==='CommonModules/Shipping/Ext/Module.bsl' &&
      ref.raw_sha256===CALLER && Object.values(pins).every(HASH) && pins.previous_snapshot!==ref.snapshot.snapshot_id);
    let target;
    const text=sourceText(opened.source,ref,handle=>{
      target=index.attachment(ref,handle,{line:8,character:17,visible_bom:false});
    });
    check(target?.line===1 && target.character===4 && same(target.candidates,['AddIn.Route.Fast','AddIn.Route.Standard']));
    binding={ref,pins,target};
    await show(source,text);
  }
  async function compare() {
    verify(source);
    original=selection(source.editor);
    checkPosition(original,source);
    check(same(original,{anchor:{line:8,character:27},active:{line:8,character:17}}),'OWNED_REVIEW_SELECTION');
    const reply=await request('compare',original);
    checkPosition(original,source);
    const {ref,pins,target}=binding;
    check(fields(reply,'source','report') && reportDigest(reply.report)===pins.report_sha256);
    let answer;
    sourceText(reply.source,ref,handle=>{
      answer=index.ownedReview(ref,handle,{...pins,original,visible_bom:false},reply.report);
    });
    check(same(answer.target,target) && answer.explanation.partial===true && answer.explanation.limitations.length===2);
    const {line,character,keyword}=target;
    check(source.doc.lineAt(line).text.slice(character,character+keyword.length)===keyword,STALE);
    highlight={anchor:{line,character},active:{line,character:character+keyword.length}};
    select(highlight);
    const {location,changed,identical,unconfirmed,limitations}=answer.explanation;
    const lines=[location,changed,identical,unconfirmed,...limitations];
    check(lines.every(line=>!(/[\p{Cc}\p{Cf}\p{Cs}\p{Zl}\p{Zp}]/u.test(line))));
    await show(review,['Сравнение Zword. Данные частичные.',...lines,
      'Исполнение на платформе не проверялось.'].join('\n'));
    checkPosition(highlight,review);
  }
  async function back() {
    checkPosition(highlight,review);
    const current=selection(source.editor);
    const reply=await request('return',current);
    checkPosition(current,review);
    check(fields(reply,'source'));
    const {ref}=binding;
    let restored;
    sourceText(reply.source,ref,handle=>{
      restored=index.attachmentReturn(ref,handle,{original,current,visible_bom:false});
    });
    await show(source);
    checkPosition(current,source);
    select(restored);
    checkPosition(original,source);
  }
  async function reopen() {
    const reply=await request('reopen');
    check(same(reply,{source:DENIED,review:DENIED}));
    channel.close(DENIED);
    await session.reset;
    return DENIED;
  }
  const commands=[['openOwnedSource',openSource],['compareOwnedComponent',compare],
    ['returnToOwnedCall',back],['reopenOwnedReview',reopen]];
  commands.forEach(([name,run],position)=>{
    add(vscode.commands.registerCommand('rentgen.'+name,async (...args)=>{
      live();
      check(session.active && !busy && stage===position && !args.length,ORDER);
      busy=true;
      const focus=window.onDidChangeWindowState(state=>{if (!state.focused) channel.close(STALE);});
      try {
        const result=await run();
        if (result!==DENIED) live();
        stage++;
        return result;
      } catch (error) {
        // An incorrect initial selection consumes no request and is retryable.
        if (error.message==='OWNED_REVIEW_SELECTION') throw error;
        const code=[STALE,'TRUST_REQUIRED','SOURCE_REF_MISMATCH','WORKBENCH_BINDING_MISMATCH'].includes(error.message)
          ? error.message : INVALID;
        channel.close(code);
        throw new Error(session.error);
      } finally { focus.dispose(); busy=false; }
    }));
  });
}

async function activateOwnedReview(vscode,context,options) {
  const start=context.subscriptions.length, session={};
  const {workspace,commands}=vscode;
  let channel,enabling;
  function stop(code) {
    if (channel) channel.close(code);
    else session.error=code;
  }
  function live() {
    const code=workspaceError(workspace);
    if (!session.error && code) stop(code);
    check(!session.error,session.error);
  }
  async function reset() {
    // A late completion of the enabling RPC must not undo this refusal.
    if (enabling) await enabling.catch(()=>{});
    await commands.executeCommand('setContext',AVAILABLE,false);
  }
  try {
    live();
    // Even if the last folder has already disappeared, this session no
    // longer belongs to the original empty window. Never resume it.
    context.subscriptions.push(workspace.onDidChangeWorkspaceFolders(()=>stop(workspaceError(workspace) || PROFILE)));
    check(fields(options,'windows') || fields(options,'root','wasmSha256'),PROFILE);
    const profile=fields(options,'windows') ? await windowsProfile(vscode,context,options.windows) :
      await privateProfile(options.root,options.wasmSha256);
    live();
    channel=connect(profile.file,code=>{
      session.error=code;
      session.reset=reset().catch(()=>{});
      session.conceal?.();
    });
    await channel.ready;
    live();
    await profile.verify();
    live();
    context.subscriptions.push({dispose:()=>channel.close()});
    register(vscode,context,profile,channel,session,live);
    enabling=Promise.resolve().then(()=>{
      live();
      return commands.executeCommand('setContext',AVAILABLE,true);
    });
    await enabling;
    enabling=undefined;
    live();
    session.active=true;
    return Object.freeze({ready:false,ownedReview:true});
  } catch (error) {
    const reason=session.error || error.message;
    channel?.close();
    await session.reset;
    for (const item of context.subscriptions.splice(start).reverse()) item.dispose();
    const code=['TRUST_REQUIRED','WORKBENCH_HASH_MISMATCH',LOST].includes(reason) ? reason : PROFILE;
    return Object.freeze({ready:false,error:code});
  }
}
module.exports={activateOwnedReview};
