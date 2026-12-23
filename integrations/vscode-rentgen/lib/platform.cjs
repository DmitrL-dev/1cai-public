'use strict';
const {NATIVE_CORE_VERSIONS}=require('./core-versions.cjs');
const fs = require('node:fs/promises');
const path = require('node:path');
const {randomUUID, createHash} = require('node:crypto');
const {isDeepStrictEqual} = require('node:util');
const {profileConfig, sourceRef} = require('./core.cjs');
const {runLifecycle} = require('./run-lifecycle.cjs');
const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

async function regular(file, max) {
  const stat = await fs.lstat(file);
  if (!stat.isFile() || stat.isSymbolicLink() || stat.size > max) throw new Error('PLATFORM_FILE_INVALID');
  return stat.size;
}
async function writeNew(file, value, max) {
  const bytes = Buffer.from(JSON.stringify(value));
  if (bytes.length > max) throw new Error('PLATFORM_FILE_LIMIT');
  const handle = await fs.open(file, 'wx');
  try { await handle.writeFile(bytes); await handle.sync(); } finally { await handle.close(); }
  return bytes;
}
async function readRequest(file) {
  const size=await regular(file,32768);
  const handle = await fs.open(file, 'r');
  try {
    const bytes = Buffer.alloc(size+1), {bytesRead} = await handle.read(bytes, 0, bytes.length, 0);
    if (bytesRead > 32768) throw new Error('PLATFORM_FILE_LIMIT');
    if (bytesRead !== size) throw new Error('PLATFORM_FILE_INVALID');
    return JSON.parse(new TextDecoder('utf-8', {fatal:true}).decode(bytes.subarray(0, bytesRead)));
  } finally { await handle.close(); }
}
async function executableHash(file) {
  if (!path.isAbsolute(file) || path.basename(file).toLowerCase() !== '1cv8.exe') throw new Error('FULL_PLATFORM_REQUIRED');
  await regular(file, 256 * 1024 * 1024);
  const handle = await fs.open(file, 'r'), hash = createHash('sha256');
  try {
    const buffer = Buffer.alloc(65536); let total = 0;
    for (;;) {
      const {bytesRead} = await handle.read(buffer, 0, buffer.length, null);
      if (!bytesRead) break;
      total += bytesRead;
      if (total > 256 * 1024 * 1024) throw new Error('PLATFORM_FILE_LIMIT');
      hash.update(buffer.subarray(0, bytesRead));
    }
    return hash.digest('hex');
  } finally { await handle.close(); }
}
function createPlatformService({root, config, client, rustIndex, trusted = () => true, cancel = () => {}}) {
  config = profileConfig(config);
  const directory = path.join(root, 'platform-runs');
  let busy = false, disposed = false, cancelled = false;
  const lifecycle = runLifecycle({rustIndex,folder:directory,kind:'platform',check,cancelled:()=>cancelled});
  function check() {
    if (disposed || !trusted()) throw new Error('TRUST_REQUIRED');
    if (!NATIVE_CORE_VERSIONS.includes(config.core_version)) throw new Error('PLATFORM_REQUIRES_DEV8');
  }
  function ticket(intent) {
    if (Object.hasOwn(intent,'savedDraft')) throw new Error('PLATFORM_REQUEST_INVALID');
    if (!Object.hasOwn(intent,'bind_save')) return undefined;
    if (intent.bind_save!==true) throw new Error('PLATFORM_REQUEST_INVALID');
    if (!rustIndex?.operation) throw new Error('SEMANTIC_MODULE_UNAVAILABLE');
    const value=rustIndex.operation({op:'bind_compile',id:intent.id},Buffer.from(JSON.stringify(intent)));
    if (!value?.saved_draft) throw new Error('PLATFORM_REQUEST_INVALID');
    return value.saved_draft;
  }
  async function safeDirectory(file) {
    const stat = await fs.lstat(file);
    if (!stat.isDirectory() || stat.isSymbolicLink()) throw new Error('PLATFORM_DIRECTORY_INVALID');
  }
  async function request(id) {
    await safeDirectory(directory);
    const run = path.join(directory, id); await safeDirectory(run);
    const value = await readRequest(path.join(run, 'request.json'));
    if (value.id !== id || value.receipt?.project_id !== config.project_id ||
      !uuid.test(value.receipt.draft_id) || !Number.isSafeInteger(value.receipt.revision) || value.receipt.revision < 1 ||
      typeof value.created_at !== 'string' || !Number.isFinite(Date.parse(value.created_at))) throw new Error('PLATFORM_REQUEST_INVALID');
    sourceRef(value.receipt.source_ref,config.project_id);
    return value;
  }
  async function list() {
    check();
    try { await safeDirectory(directory); } catch (error) { if (error.code === 'ENOENT') return []; throw error; }
    const rows = [];
    const dir = await fs.opendir(directory);
    let count = 0;
    for await (const entry of dir) {
      if (++count > 1000) throw new Error('PLATFORM_HISTORY_LIMIT');
      if (!uuid.test(entry.name)) continue;
      try { rows.push(await request(entry.name)); }
      catch (error) { if (error.code === 'ENOENT') continue; throw error; }
    }
    check(); return rows.sort((a,b)=>b.created_at.localeCompare(a.created_at));
  }
  async function start(receipt, platform) {
    check(); if (busy) throw new Error('PLATFORM_RUNNING'); busy = true; cancelled = false;
    let id;
    try {
      sourceRef(receipt.source_ref, config.project_id);
      const saved = await client.proposal(receipt.draft_id, receipt.revision);
      if (!isDeepStrictEqual(saved.receipt, receipt)) throw new Error('DRAFT_REVISION_MISMATCH');
      const platformHash = await executableHash(platform); check();
      if (cancelled) throw new Error('PLATFORM_CANCELLED');
      await fs.mkdir(directory, {recursive:true}); await safeDirectory(directory);
      if ((await list()).length >= 1000) throw new Error('PLATFORM_HISTORY_LIMIT');
      const intent = {id:randomUUID(),receipt,platform,platformHash,created_at:new Date().toISOString(),
        ...(config.semantic?.compile_save ? {bind_save:true} : {})};
      const savedDraft=ticket(intent);
      id = intent.id; const run = path.join(directory, id); await fs.mkdir(run);
      const proposal = path.join(run, 'proposal.json');
      await writeNew(proposal, saved.proposal, 1536 * 1024);
      const bytes=await writeNew(path.join(run, 'request.json'), intent, 32768);
      return await lifecycle.submit(id,bytes,'PLATFORM_CANCELLED',async()=>{
        const report = await client.platformCheck({id,ref:receipt.source_ref,contentId:receipt.proposal_content_id,
          proposal,platform,platformHash,...(savedDraft ? {savedDraft} : {})});
        check(); if (cancelled) throw new Error('PLATFORM_CANCELLED');
        return {run_id:id,status:'completed',report};
      });
    } catch (error) {
      if (id) throw new Error(`${error.message}; запуск ${id}. Получите сохранённый результат по этому номеру.`, {cause:error});
      throw error;
    } finally { busy = false; }
  }
  async function verifyInputs(id, selected) {
    check();
    if (busy) throw new Error('PLATFORM_RUNNING');
    if (!uuid.test(id)) throw new Error('INVALID_OPERATION_ID');
    busy=true; cancelled=false;
    const active=()=>{
      check();
      if (cancelled) throw new Error('PLATFORM_CANCELLED');
    };
    try {
      const intent=await request(id);
      active();
      if (selected!==undefined && !isDeepStrictEqual(intent,selected)) throw new Error('PLATFORM_REQUEST_INVALID');
      const savedDraft=ticket(intent);
      const result=await client.compileInputs(savedDraft ? {...intent,savedDraft} : intent);
      active();
      const latest=await request(id);
      active();
      if (!isDeepStrictEqual(intent,latest)) throw new Error('PLATFORM_REQUEST_INVALID');
      return result;
    } finally {busy=false;}
  }
  async function inspect(id) {
    check();
    if (!uuid.test(id)) throw new Error('INVALID_OPERATION_ID');
    let intent,result,savedDraft;
    if (config.semantic?.compile_save && !rustIndex?.operation) throw new Error('SEMANTIC_MODULE_UNAVAILABLE');
    if (rustIndex?.operation) {
      // A directly entered Core run may have no Companion directory.
      try { await safeDirectory(directory); await safeDirectory(path.join(directory,id)); intent=true; }
      catch (error) { if (error.code!=='ENOENT') throw error; }
      if (intent) {
        intent=await request(id); check();
        savedDraft=ticket(intent);
        const saved=await client.proposal(intent.receipt.draft_id,intent.receipt.revision);
        if (!isDeepStrictEqual(saved.receipt,intent.receipt)) throw new Error('DRAFT_REVISION_MISMATCH');
      }
    }
    check();
    try { result=await client.platformResult(id); }
    catch (error) {
      if (!intent || error.message!=='PLATFORM_RUN_NOT_FOUND') throw error;
      result={run_id:id,status:'incomplete',request:null};
    }
    check();
    if (!intent) return result;
    if (result.run_id!==id || result.status==='completed' && (
      result.report?.run_id!==id || result.report.platform_executable_sha256!==intent.platformHash ||
      !isDeepStrictEqual(result.report.saved_draft,savedDraft) ||
      result.report.proposal_content_id!==intent.receipt.proposal_content_id ||
      !isDeepStrictEqual(result.report.source_ref,intent.receipt.source_ref)
    )) throw new Error('PLATFORM_RESULT_MISMATCH');
    return lifecycle.inspect(intent,result);
  }
  return {start, list, inspect, verifyInputs, get running() {return busy;},
    cancel() {cancelled = true; if (busy) cancel();},
    dispose() {disposed = true; if (busy) cancel();},
  };
}
module.exports = {createPlatformService};
