'use strict';
const assert = require('node:assert/strict');
const {fork} = require('node:child_process');
const {createHash} = require('node:crypto');
const {once} = require('node:events');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const {navigationStorage} = require('../lib/navigation-storage.cjs');
const {loadIndex} = require('../lib/rust-index.cjs');
const {createWorkbenchState} = require('../lib/workbench-state.cjs');
const wasm = process.env.RENTGEN_TEST_WORKBENCH_WASM;
const project_id = '11111111-1111-4111-8111-111111111111';
const config = {schema:1,project_id,core_version:'0.1.0.dev20',python:'C:\\kit\\python.exe',registry:'C:\\kit\\registry.sqlite3'};
const snapshot = {project_id,snapshot_id:'a'.repeat(64),manifest_hash:'a'.repeat(64)};
const revision = n => ({snapshot,query:'Склад',selection:{kind:'draft',draft_id:'22222222-2222-4222-8222-222222222222',revision:n}});
const conflict = /WORKBENCH_STATE_CONFLICT/;

async function open(root, hash, legacyWasm=false) {
  const host = {env:{appName:'Test'},workspace:{isTrusted:true,workspaceFolders:[{uri:{scheme:'file',fsPath:root}}]}};
  const runtime = await loadIndex(root,hash);
  const engine = legacyWasm ? {storage:runtime.storage} : runtime;
  return createWorkbenchState(navigationStorage(host,root,engine,{get:()=>undefined}),config);
}

async function fixture(t) {
  const root = await fs.mkdtemp(path.join(os.tmpdir(),'rentgen-window-'));
  t.after(()=>fs.rm(root,{recursive:true,force:true}));
  const bytes = await fs.readFile(wasm);
  const hash = createHash('sha256').update(bytes).digest('hex');
  await fs.writeFile(path.join(root,'workbench.wasm'),bytes,{flag:'wx'});
  const first = await open(root,hash);
  return {root,hash,first,next:(legacy=false)=>open(root,hash,legacy),
    target:async()=>path.join(root,(await fs.readdir(root)).find(name=>/^navigation-[a-f0-9]+\.json$/.test(name)))};
}

// Both children must have finished the real sync of their private files
// before the parent releases the competing directory renames.
async function writer([root, hash, n, mode]) {
  const state = await open(root,hash);
  assert.deepEqual(await state.load(),revision(1));
  const rename = fs.rename;
  fs.rename = async (src,dest) => {
    if (!dest.endsWith('.publishing')) return rename(src,dest);
    const ready = once(process,'message');
    process.send('ready');
    await ready;
    await rename(src,dest);
    if (mode==='crash') process.exit(0);
  };
  try {
    if (n==='0') await state.clear();
    else await state.save(revision(Number(n)));
    process.send('committed');
  } catch (error) { process.send(error.message); }
  process.disconnect();
}

function start(t, f, n, mode='race') {
  const child = fork(__filename,['writer',f.root,f.hash,String(n),mode],{execArgv:[]});
  t.after(()=>{if (child.exitCode===null && child.signalCode===null) child.kill();});
  const received = [];
  child.on('message',msg=>received.push(msg));
  const exited = once(child,'exit');
  return {
    ready:Promise.race([once(child,'message'),exited]).then(([value])=>assert.equal(value,'ready')),
    async release() {
      child.send('publish');
      const [code] = await exited;
      assert.equal(code,0);
      assert.equal(received.length,mode==='crash'?1:2);
      return received[1];
    }
  };
}

if (process.send && process.argv[2]==='writer') {
  writer(process.argv.slice(3)).catch(error=>{console.error(error);process.exit(1);});
} else {
  const test = require('node:test');
  const options = {skip:!wasm, timeout:30000};

  test('the pinned Rust module separates rejected read operations from denied writes',options,async t=>{
    const {root,hash}=await fixture(t);
    const runtime=await loadIndex(root,hash);
    assert.equal(runtime.readRefused('source-read','PROJECT_FORBIDDEN'),true);
    assert.equal(runtime.readRefused('draft-history','PROJECT_ACCESS_UNAVAILABLE'),true);
    assert.equal(runtime.readRefused('draft-save','PROJECT_FORBIDDEN'),false);
    assert.equal(runtime.readRefused('snapshot-git-base','PROJECT_FORBIDDEN'),false);
    assert.equal(runtime.readRefused('module-source','SNAPSHOT_NOT_FOUND'),false);
  });

  for (const legacy of [false,true]) {
    test('a stale window must reload before save or reset, older runtime = '+legacy,options,async t=>{
      const f = await fixture(t);
      const other = await f.next(legacy);
      assert.equal(await other.load(),null);
      await f.first.save(revision(1));
      await assert.rejects(other.save(revision(2)),conflict);
      await assert.rejects(other.clear(),conflict);
      await assert.rejects(other.reset(snapshot,'change'),conflict);
      assert.deepEqual(await other.reload(),revision(1));
      const file = await f.target();
      const before = await fs.stat(file,{bigint:true});
      await other.save(revision(1));
      const after = await fs.stat(file,{bigint:true});
      assert.deepEqual([after.ino,after.mtimeNs],[before.ino,before.mtimeNs]);
      await f.first.save(revision(2));
      await assert.rejects(other.save(revision(1)),conflict);
      await assert.rejects(other.clear(),conflict);
      await assert.rejects(other.reset(snapshot,'change'),conflict);
      assert.deepEqual(await (await f.next()).load(),revision(2));
      await f.first.save(revision(1));
      await assert.rejects(other.clear(),conflict);
      assert.deepEqual(await other.reload(),revision(1));
      await other.clear();
      await assert.rejects(f.first.save(revision(3)),conflict);
      assert.equal(await f.first.reload(),null);
      await f.first.save(revision(3));
      assert.deepEqual(await other.load(),revision(3));
    });
  }

  for (const n of [0,3]) {
    test('independent writers admit exactly one '+(n?'save/save':'save/reset')+' winner',options,async t=>{
      const f = await fixture(t);
      await f.first.save(revision(1));
      const children = [start(t,f,2),start(t,f,n)];
      await Promise.all(children.map(c=>c.ready));
      const outcomes = await Promise.all(children.map(c=>c.release()));
      assert.deepEqual([...outcomes].sort(),['WORKBENCH_STATE_CONFLICT','committed']);
      const value = outcomes[0]==='committed'?revision(2):n?revision(n):null;
      assert.deepEqual(await (await f.next()).load(),value);
      assert.equal((await fs.readdir(f.root)).length,2);
    });
  }

  test('explicit reload after a process dies inside publication never promotes the unsaved choice',options,async t=>{
    const f = await fixture(t);
    await f.first.save(revision(1));
    const child = start(t,f,2,'crash');
    await child.ready;
    await child.release();
    const target = await f.target();
    const slot = target+'.publishing';
    assert.equal((await fs.readdir(slot)).length,1);
    const other = await f.next();
    assert.deepEqual(await other.load(),revision(1));
    await assert.rejects(other.save(revision(3)),conflict);
    assert.deepEqual(await other.reload(),revision(1));
    assert.equal((await fs.readdir(f.root)).filter(s=>s.endsWith('.interrupted')).length,1);
    await other.save(revision(3));
    await fs.mkdir(slot);
    await other.save(revision(4));
    assert.deepEqual(await f.first.load(),revision(4));
    await assert.rejects(fs.lstat(slot),{code:'ENOENT'});
  });

  test('unexpected files in the publication slot are preserved',options,async t=>{
    const f = await fixture(t);
    await f.first.save(revision(1));
    const slot = (await f.target())+'.publishing';
    await fs.mkdir(slot);
    await fs.writeFile(path.join(slot,'other'),'unrelated');
    await assert.rejects(f.first.save(revision(2)),conflict);
    await assert.rejects(f.first.reload(),/WORKBENCH_STATE_INVALID/);
    assert.equal(await fs.readFile(path.join(slot,'other'),'utf8'),'unrelated');
    const fake = path.join(slot,'11111111-1111-4111-8111-111111111111.json');
    await fs.rename(path.join(slot,'other'),fake);
    await assert.rejects(f.first.clear(),conflict);
    await assert.rejects(f.first.reload(),/WORKBENCH_STATE_INVALID/);
    assert.equal(await fs.readFile(fake,'utf8'),'unrelated');
    assert.deepEqual(await (await f.next()).load(),revision(1));
  });

  test('a removed record is distinct from a reset or a window that never loaded a file',options,async t=>{
    const f = await fixture(t);
    await f.first.save(revision(1));
    const file = await f.target();
    await fs.unlink(file);
    await assert.rejects(f.first.save(revision(1)),conflict);
    await assert.rejects(f.first.save(revision(2)),conflict);
    await assert.rejects(f.first.clear(),conflict);
    await assert.rejects(fs.lstat(file),{code:'ENOENT'});
    assert.equal(await f.first.reload(),null);
    await f.first.save(revision(2));
    assert.deepEqual(await (await f.next()).load(),revision(2));
  });

  test('a delayed writer cannot finish after its unique proposal is put aside',options,async t=>{
    const f = await fixture(t);
    await f.first.save(revision(1));
    const other = await f.next();
    assert.deepEqual(await other.load(),revision(1));
    const target = await f.target();
    let arrive, release;
    const publishing = new Promise(resolve=>{arrive=resolve;});
    const delayed = new Promise(resolve=>{release=resolve;});
    const rename = fs.rename;
    t.after(()=>{fs.rename=rename;});
    fs.rename=async(src,dest)=>{
      if (dest===target) {
        fs.rename=rename;
        arrive();
        await delayed;
      }
      return rename(src,dest);
    };
    const pending=f.first.save(revision(2));
    try {
      await publishing;
      await assert.rejects(other.save(revision(3)),conflict);
      assert.deepEqual(await other.reload(),revision(1));
      await other.save(revision(3));
    } finally { release(); }
    await assert.rejects(pending,conflict);
    assert.deepEqual(await (await f.next()).load(),revision(3));
  });
}
