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

function navigationStorage(vscode, root, runtime, legacy) {
  if (!runtime?.storage) throw new Error('INVALID_WORKBENCH_RUNTIME');
  const workspace = workspaceKey(vscode);
  const target = path.join(root,'navigation-'+workspace+'.json');
  const check = () => valid(workspaceKey(vscode) === workspace);
  async function current() {
    check();
    valid((await fs.lstat(root)).isDirectory());
    const info = await fs.lstat(target).catch(error => {
      if (error.code !== 'ENOENT') throw error;
    });
    check();
    if (info) valid(info.isFile() && info.nlink === 1);
    return info;
  }
  return Object.freeze({
    async get(key) {
      valid(key === WORKBENCH_STATE_KEY);
      const info = await current();
      if (!info) return legacy.get(key);
      valid(info.size > 0 && info.size <= limit);
      const file = await fs.open(target,'r');
      try {
        const stat = await file.stat();
        valid(stat.isFile() && stat.nlink === 1 && info.dev === stat.dev && info.ino === stat.ino);
        const bytes = Buffer.alloc(info.size+1);
        const {bytesRead} = await file.read(bytes,0,bytes.length,0);
        valid(bytesRead === info.size);
        check();
        const result = runtime.storage('load',workspace,bytes.subarray(0,bytesRead));
        valid(Object.hasOwn(result,'state'));
        return result.state ?? undefined;
      } finally { await file.close(); }
    },
    async update(key, value) {
      valid(key === WORKBENCH_STATE_KEY);
      const before = await current();
      const {record} = value === undefined ? runtime.storage('clear',workspace,Buffer.alloc(0)) :
        runtime.storage('save',workspace,Buffer.from(JSON.stringify(value)));
      valid(typeof record === 'string' && Buffer.byteLength(record) <= limit);
      const tmp = target+'.'+randomUUID()+'.pending';
      const file = await fs.open(tmp,'wx',0o600);
      try {
        try {
          check();
          await file.writeFile(record);
          await file.sync();
        } finally { await file.close(); }
        const after = await current();
        valid(before?.dev === after?.dev && before?.ino === after?.ino && before?.mtimeMs === after?.mtimeMs);
        await fs.rename(tmp,target);
      } catch (error) {
        await fs.unlink(tmp).catch(()=>{});
        throw error;
      }
    }
  });
}
module.exports = {navigationStorage};
