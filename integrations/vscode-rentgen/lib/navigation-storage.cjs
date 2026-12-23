'use strict';
// VS Code's Memento adapter remains the default. In the opt-in mode the
// runtime owns the on-disk format. The host only supplies local I/O and a
// workspace identifier. Restoring the descriptor still goes through Core.
const fs = require('node:fs/promises');
const path = require('node:path');
const {createHash,randomUUID} = require('node:crypto');
const {WORKBENCH_STATE_KEY,MAX_STATE_BYTES} = require('./workbench-state.cjs');
const limit = MAX_STATE_BYTES + 512;
function valid(ok) { if (!ok) throw new Error('WORKBENCH_STATE_INVALID'); }

function workspaceKey(vscode) {
  const {workspaceFolders:folders,workspaceFile:file,isTrusted} = vscode.workspace;
  if (!isTrusted) throw new Error('TRUST_REQUIRED');
  const local = uri => {
    valid(uri?.scheme === 'file' && typeof uri.fsPath === 'string' && path.isAbsolute(uri.fsPath));
    return path.normalize(uri.fsPath);
  };
  valid(Array.isArray(folders) && folders.length > 0 && folders.length <= 64);
  const scope = JSON.stringify([vscode.env.appName, file && local(file), folders.map(f => local(f.uri))]);
  return createHash('sha256').update(scope).digest('hex');
}

function conflict() { throw new Error('WORKBENCH_STATE_CONFLICT'); }
function sameFile(a,b) {
  return a.dev === b.dev && a.ino === b.ino && a.size === b.size && a.mtimeNs === b.mtimeNs;
}
const big = {bigint:true};
async function optional(file) {
  try { return await fs.lstat(file,big); }
  catch (error) { if (error.code !== 'ENOENT') throw error; }
}
async function removeEmpty(dir) {
  try { await fs.rmdir(dir); }
  catch (error) {
    if (!['ENOENT','EEXIST','ENOTEMPTY','EPERM','EACCES'].includes(error.code)) throw error;
  }
}

// A nonempty directory cannot be replaced by a competing rename. After the
// unique proposal moves to the target the slot is empty. A late cleanup can
// never remove another writer's proposal, even when that writer just won.
async function publish(target, bytes, check, validate, busy) {
  const id = randomUUID();
  const temp = target+'.'+id+'.pending';
  const slot = target+'.publishing';
  const name = id+'.json';
  let dir = temp, owned = false;
  check();
  await fs.mkdir(temp,{mode:0o700});
  try {
    const file = await fs.open(path.join(temp,name),'wx',0o600);
    owned = true;
    try {
      check();
      await file.writeFile(bytes);
      await file.sync();
    } finally { await file.close(); }
    const staged = await fs.lstat(path.join(temp,name),big);
    valid(staged.isFile() && staged.nlink === 1n && staged.size === BigInt(bytes.length));
    check();
    const previous = await optional(slot);
    if (previous) {
      valid(previous.isDirectory());
      await removeEmpty(slot);
    }
    check();
    try { await fs.rename(temp,slot); }
    catch (error) {
      if (['EEXIST','ENOTEMPTY','EPERM','EACCES'].includes(error.code)) {
        const holder = await optional(slot);
        if (holder) {
          valid(holder.isDirectory());
          busy(holder);
        }
        conflict();
      }
      throw error;
    }
    dir = slot;
    const token = await validate(staged);
    check();
    try { await fs.rename(path.join(dir,name),target); }
    catch (error) {
      if (error.code === 'ENOENT') conflict();
      throw error;
    }
    owned = false;
    return token;
  } finally {
    if (owned) await fs.unlink(path.join(dir,name)).catch(error=>{if(error.code!=='ENOENT') throw error;});
    await removeEmpty(dir);
  }
}

// Only a deliberate reload after contention can put aside an unfinished
// proposal. Move the specific file, never the slot, so a newly acquired
// publication cannot be displaced. A delayed writer then loses its rename.
async function recover(target, holder, check, verify) {
  const slot = target+'.publishing';
  check();
  const now = await optional(slot);
  if (!now) return;
  valid(now.isDirectory());
  if (!sameFile(now,holder)) conflict();
  const dir = await fs.opendir(slot);
  let entry;
  try {
    entry = await dir.read();
    if (!entry) return;
    valid(entry.isFile() && /^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}\.json$/.test(entry.name) &&
      !await dir.read());
  } finally { await dir.close(); }
  const file = path.join(slot,entry.name);
  const staged = await optional(file);
  if (!staged) return;
  valid(staged.isFile() && staged.nlink === 1n && staged.size > 0n && staged.size <= BigInt(limit));
  await verify(file);
  const owner = await optional(slot);
  if (!owner || !sameFile(now,owner)) conflict();
  check();
  await fs.rename(file,target+'.'+randomUUID()+'.interrupted');
  await removeEmpty(slot);
}

function navigationStorage(vscode, root, runtime, legacy) {
  if (!runtime?.storage) throw new Error('INVALID_WORKBENCH_RUNTIME');
  const workspace = workspaceKey(vscode);
  const target = path.join(root,'navigation-'+workspace+'.json');
  const check = () => valid(workspaceKey(vscode) === workspace);
  let observed, blockedBy;
  function version(info, bytes, expected) {
    const stat = info ? [info.dev,info.ino,info.mtimeNs,info.size].map(String) : null;
    if (runtime.storageVersion) {
      const token = runtime.storageVersion({workspace,stat,expected},bytes);
      valid(typeof token === 'string' && /^[a-f0-9]{64}$/.test(token));
      return token;
    }
    // Compatibility with older pinned WASM images without workbench_version.
    const token = createHash('sha256').update(JSON.stringify([workspace,stat])).update(bytes).digest('hex');
    if (expected !== undefined && token !== expected) conflict();
    return token;
  }
  async function read(expected, filename=target) {
    check();
    valid((await fs.lstat(root)).isDirectory());
    const info = await optional(filename);
    if (info) valid(info.isFile() && info.nlink === 1n);
    let bytes = Buffer.alloc(0);
    if (info && info.size > 0n && info.size <= BigInt(limit)) {
      const file = await fs.open(filename,'r');
      try {
        const stat = await file.stat(big);
        if (!sameFile(stat,info) || !stat.isFile() || stat.nlink !== 1n) conflict();
        const buffer = Buffer.alloc(Number(info.size)+1);
        const {bytesRead} = await file.read(buffer,0,buffer.length,0);
        if (BigInt(bytesRead) !== info.size || !sameFile(stat,await file.stat(big))) conflict();
        bytes = buffer.subarray(0,bytesRead);
      } finally { await file.close(); }
    }
    check();
    return {present:!!info,bytes,token:version(info,bytes,expected)};
  }
  async function load(key, refresh) {
    valid(key === WORKBENCH_STATE_KEY);
    check();
    // Validate the observed descriptor for this window. update() always
    // reads the actual file again under the claim, including for a reset.
    const row = !refresh && observed ? observed : await read();
    observed = row;
    if (!row.present) return legacy.get(key);
    valid(row.bytes.length > 0);
    const result = runtime.storage('load',workspace,row.bytes);
    valid(Object.hasOwn(result,'state'));
    return result.state ?? undefined;
  }
  return Object.freeze({
    get: key => load(key,true),
    peek: key => load(key,false),
    async recover() {
      if (blockedBy) {
        valid((await fs.lstat(root)).isDirectory());
        await recover(target,blockedBy,check,async file=>{
          const row = await read(undefined,file);
          valid(row.present && row.bytes.length > 0 &&
            Object.hasOwn(runtime.storage('load',workspace,row.bytes),'state'));
        });
        blockedBy = undefined;
      }
    },
    async update(key, value) {
      valid(key === WORKBENCH_STATE_KEY);
      if (!observed || value === undefined) observed = await read(observed?.token);
      const {record} = value === undefined ? runtime.storage('clear',workspace,Buffer.alloc(0)) :
        runtime.storage('save',workspace,Buffer.from(JSON.stringify(value)));
      valid(typeof record === 'string' && Buffer.byteLength(record) <= limit);
      check();
      const bytes = Buffer.from(record);
      if (bytes.equals(observed.bytes)) {
        await read(observed.token);
        return;
      }
      valid((await fs.lstat(root)).isDirectory());
      const token = await publish(target,bytes,check,async staged=>{
        await read(observed.token);
        return version(staged,bytes);
      },holder=>{blockedBy=holder;});
      observed = {token,bytes,present:true};
      blockedBy = undefined;
    },
  });
}
module.exports = {navigationStorage};
