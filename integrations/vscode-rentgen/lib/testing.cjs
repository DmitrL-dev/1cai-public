'use strict';
const {NATIVE_CORE_VERSIONS}=require('./core-versions.cjs');
const fs=require('node:fs/promises'),path=require('node:path'),{randomUUID}=require('node:crypto'),{isDeepStrictEqual}=require('node:util');
const {profileConfig,sourceRef}=require('./core.cjs');
const {validateProfiles,validateTests}=require('./tests-result.cjs');
const {runLifecycle}=require('./run-lifecycle.cjs');
const uuid=/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
async function directory(file){const s=await fs.lstat(file);if(!s.isDirectory()||s.isSymbolicLink())throw new Error('TEST_DIRECTORY_INVALID');}
async function read(file){
 const stat=await fs.lstat(file);if(!stat.isFile()||stat.isSymbolicLink()||stat.size>65536)throw new Error('TEST_REQUEST_INVALID');
 const handle=await fs.open(file,'r');
 try{
  const bytes=Buffer.alloc(stat.size+1),{bytesRead}=await handle.read(bytes,0,bytes.length,0);
  if(bytesRead!==stat.size)throw new Error('TEST_REQUEST_INVALID');
  return JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(bytes.subarray(0,bytesRead)));
 }finally{await handle.close();}
}
async function write(file,value,max){
 const bytes=Buffer.from(JSON.stringify(value));if(bytes.length>max)throw new Error('TEST_INPUT_LIMIT');
 const handle=await fs.open(file+'.pending','wx');
 try{await handle.writeFile(bytes);await handle.sync();}finally{await handle.close();}
 await fs.rename(file+'.pending',file);
 return bytes;
}
function createTestService({root,config,client,rustIndex,trusted=()=>true,cancel=()=>{}}){
 config=profileConfig(config);const folder=path.join(root,'test-runs');let busy=false,disposed=false,cancelled=false;
 const lifecycle=runLifecycle({rustIndex,folder,kind:'tests',check,cancelled:()=>cancelled});
 function check(){if(disposed||!trusted())throw new Error('TRUST_REQUIRED');if(!NATIVE_CORE_VERSIONS.includes(config.core_version))throw new Error('TEST_REQUIRES_DEV8');}
 async function request(id){
  if(!uuid.test(id))throw new Error('INVALID_OPERATION_ID');await directory(folder);await directory(path.join(folder,id));const r=await read(path.join(folder,id,'request.json'));
  if(r.id!==id||r.receipt?.project_id!==config.project_id||!uuid.test(r.receipt.draft_id)||!Number.isSafeInteger(r.receipt.revision)||r.receipt.revision<1||typeof r.created_at!=='string'||!Number.isFinite(Date.parse(r.created_at)))throw new Error('TEST_REQUEST_INVALID');
  sourceRef(r.receipt.source_ref,config.project_id);validateProfiles([r.profile]);return r;
 }
 async function list(){
  check();await client.head();try{await directory(folder);}catch(e){if(e.code==='ENOENT')return [];throw e;}
  const rows=[];let count=0;for await(const entry of await fs.opendir(folder)){if(++count>1000)throw new Error('TEST_HISTORY_LIMIT');if(uuid.test(entry.name)){try{rows.push(await request(entry.name));}catch(e){if(e.code!=='ENOENT')throw e;}}}check();return rows.sort((a,b)=>b.created_at.localeCompare(a.created_at));
 }
 async function profiles(){check();const values=validateProfiles(await client.testProfiles());check();return values.filter(p=>p.enabled);}
 async function saved(receipt){sourceRef(receipt.source_ref,config.project_id);const value=await client.proposal(receipt.draft_id,receipt.revision);if(!isDeepStrictEqual(value.receipt,receipt))throw new Error('DRAFT_REVISION_MISMATCH');check();return value;}
 async function start(receipt,profileId){
  check();if(busy)throw new Error('TEST_RUNNING');busy=true;cancelled=false;let id;
  try{
   const value=await saved(receipt),profile=(await profiles()).find(p=>p.profile_id===profileId);if(!profile)throw new Error('TEST_PROFILE_UNAVAILABLE');
   await fs.mkdir(folder,{recursive:true});await directory(folder);if((await list()).length>=1000)throw new Error('TEST_HISTORY_LIMIT');
   check();if(cancelled)throw new Error('TEST_CANCELLED');id=randomUUID();const run=path.join(folder,id);await fs.mkdir(run);const file=path.join(run,'proposal.json');
   await write(file,value.proposal,1536*1024);
   const intent={id,receipt,profile,created_at:new Date().toISOString()};
   const bytes=await write(path.join(run,'request.json'),intent,65536);
   return await lifecycle.submit(id,bytes,'TEST_CANCELLED',async()=>{
    const report=await client.testCheck({id,receipt,proposal:value.proposal,file,profile});
    check();if(cancelled)throw new Error('TEST_CANCELLED');
    validateTests(report,id,receipt,value.proposal,profile);return {run_id:id,status:'completed',report};
   });
  }catch(error){if(id)throw new Error(`${error.message}; запуск ${id}. Получите сохранённый результат.`,{cause:error});throw error;}finally{busy=false;}
 }
 async function inspect(id){
  check();const intent=await request(id),value=await saved(intent.receipt);let result;
  try{result=await client.testResult(id);}catch(error){if(error.message!=='PLATFORM_RUN_NOT_FOUND')throw error;result={run_id:id,status:'incomplete',request:null};}
  check();if(result.run_id!==id||!['completed','failed','incomplete'].includes(result.status))throw new Error('TEST_RESULT_MISMATCH');
  if(result.request!==null){const r=result.request;if(r?.project_id!==config.project_id||r.run_id!==id||r.input?.profile_id!==intent.profile.profile_id||r.input.proposal_content_id!==intent.receipt.proposal_content_id||!isDeepStrictEqual(r.input.source_ref,intent.receipt.source_ref))throw new Error('TEST_RESULT_MISMATCH');}
  if(result.status==='completed'){if(!result.request)throw new Error('TEST_RESULT_MISMATCH');validateTests(result.report,id,intent.receipt,value.proposal,intent.profile);return lifecycle.inspect(intent,{run_id:id,status:'completed',report:result.report},result.request);}
  if(result.status==='failed'&&(result.failure?.run_id!==id||result.failure.project_id!==config.project_id))throw new Error('TEST_RESULT_MISMATCH');
  return lifecycle.inspect(intent,result);
 }
 // Read-only dossier bound to the saved intent; admitted by the advertised Core
 // operation, never by the published version allowlist. It starts no test run.
 async function qualify(id,{receipt=null}={}){
  if(disposed||!trusted())throw new Error('TRUST_REQUIRED');
  const intent=await request(id);if(receipt!==null&&!isDeepStrictEqual(intent.receipt,receipt))throw new Error('TEST_RESULT_MISMATCH');
  const value=await client.proposal(intent.receipt.draft_id,intent.receipt.revision);if(!isDeepStrictEqual(value.receipt,intent.receipt))throw new Error('DRAFT_REVISION_MISMATCH');
  const dossier=await client.testQualify(id);if(disposed||!trusted())throw new Error('TRUST_REQUIRED');
  const b=dossier.binding;
  if(b!==null&&(b?.profile_id!==intent.profile.profile_id||b.proposal_content_id!==intent.receipt.proposal_content_id||!isDeepStrictEqual(b.source_ref,intent.receipt.source_ref)))throw new Error('TEST_RESULT_MISMATCH');
  if(dossier.profile!==null&&dossier.profile.profile_id!==intent.profile.profile_id)throw new Error('TEST_RESULT_MISMATCH');
  if(dossier.run_status==='completed'&&(b===null||dossier.candidate_sha256!==null&&dossier.candidate_sha256!==value.proposal.replacement.raw_sha256))throw new Error('TEST_RESULT_MISMATCH');
  return {dossier,intent};
 }
 return {start,list,profiles,inspect,qualify,get running(){return busy;},cancel(){cancelled=true;if(busy)cancel();},dispose(){disposed=true;if(busy)cancel();}};
}
module.exports={createTestService};
