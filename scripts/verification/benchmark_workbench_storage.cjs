'use strict';
// Run in a fresh Node process. Only the editor host supplies filesystem IO.
const path=require('node:path'), fs=require('node:fs/promises'), assert=require('node:assert/strict');
const {createHash}=require('node:crypto');
const [lib,wasm,scratch]=process.argv.slice(2).map(p=>path.resolve(p));
const {loadIndex}=require(path.join(lib,'rust-index.cjs'));
const {navigationStorage}=require(path.join(lib,'navigation-storage.cjs'));
const {createWorkbenchState}=require(path.join(lib,'workbench-state.cjs'));
const project_id='11111111-1111-4111-8111-111111111111';
const config={schema:1,project_id,core_version:'0.1.0.dev20',python:'C:\\kit\\python.exe',registry:'C:\\state\\registry.sqlite3'};
const snapshot={project_id,snapshot_id:'a'.repeat(64),manifest_hash:'a'.repeat(64)};
function entry(revision) {
  return {snapshot,query:'Остатки',selection:{kind:'draft',draft_id:'33333333-3333-4333-8333-333333333333',revision}};
}
async function measure(){
  const root=await fs.mkdtemp(path.join(scratch,'nav-pair-'));
  const bytes=await fs.readFile(wasm);
  const hash=createHash('sha256').update(bytes).digest('hex');
  const host={env:{appName:'Workbench'},workspace:{isTrusted:true,workspaceFolders:[{uri:{scheme:'file',fsPath:path.join(root,'workspace')}}]}};
  await fs.writeFile(path.join(root,'workbench.wasm'),bytes,{flag:'wx'});
  const open=async()=>createWorkbenchState(navigationStorage(host,root,await loadIndex(root,hash),{get:()=>undefined}),config);
  const state=await open();
  const count=Number(process.env.RENTGEN_NAV_ITERATIONS ?? 128);
  assert.ok(Number.isInteger(count) && count>=32 && count<=4096);
  for(let n=1;n<=12;++n)await state.save(entry(n));
  const t=process.hrtime.bigint;
  const a=t();
  for(let n=1;n<=count;++n)await state.save(entry(n));
  const b=t();
  for(let n=1;n<=count;++n)assert.deepEqual(await state.load(),entry(count));
  const c=t();
  for(let n=1;n<=count;++n)await state.save(entry(count));
  const d=t();
  assert.deepEqual(await (await open()).load(),entry(count));
  // Isolate publishing a reset after Core has admitted the target. Alternate
  // snapshots to require a real replacement each time, even on a warm path.
  const heads=['b','c'].map(c=>({project_id,snapshot_id:c.repeat(64),manifest_hash:c.repeat(64)}));
  const reset=i=>({snapshot:heads[i%2],query:'Остатки',selection:null});
  const e=t();
  for(let n=1;n<=count;++n) {
    const value=reset(n);
    if(state.reset) await state.reset(value.snapshot,value.query);
    else {await state.clear();await state.save(value);}
  }
  const f=t();
  assert.deepEqual(await (await open()).load(),reset(count));
  const out={hash,count,per_save_us:Number(b-a)/1e3/count,per_load_us:Number(c-b)/1e3/count,
    per_repeat_us:Number(d-c)/1e3/count,per_reset_us:Number(f-e)/1e3/count,
    reset_writes:state.reset?1:2,max_rss_kib:process.resourceUsage().maxRSS};
  const pending=await fs.readdir(root);
  assert.equal(pending.length,2);
  for(const name of pending) {
    assert.ok(/^navigation-[a-f0-9]{64}\.json$/.test(name)||name==='workbench.wasm');
    await fs.unlink(path.join(root,name));
  }
  await fs.rmdir(root);
  console.log(JSON.stringify(out));
}
measure().catch(e=>{console.error(e);process.exitCode=1});
