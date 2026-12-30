'use strict';
// The isolated Linux job drives a single Companion session over two pipes.
// No editor API, report file, analyzer output, project path or executable argument.
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const {fstatSync} = require('node:fs');
const {createInterface} = require('node:readline');
const {sourceRef,sourceText} = require('../../integrations/vscode-rentgen/lib/core.cjs');
const {loadIndex} = require('../../integrations/vscode-rentgen/lib/rust-index.cjs');

function reportDigest(report) {
  const encoded=JSON.stringify(report,(_key,value)=>{
    if (!value || typeof value!=='object' || Array.isArray(value)) return value;
    return Object.fromEntries(Object.keys(value).sort().map(key=>[key,value[key]]));
  });
  return createHash('sha256').update(encoded).digest('hex');
}

let stage='load';
async function run() {
  assert.equal(process.platform,'linux');
  assert.equal(process.arch,'x64');
  assert.equal(process.argv.length,4);
  assert(fstatSync(0).isFIFO() && fstatSync(1).isFIFO());
  const [, ,root,wasm_sha256]=process.argv;
  const index=await loadIndex(root,wasm_sha256);
  const frames=createInterface({input:process.stdin,crlfDelay:Infinity})[Symbol.asyncIterator]();
  async function request(operation) {
    stage=operation;
    process.stdout.write(operation+'\n');
    const {value,done}=await frames.next();
    assert(!done && Buffer.byteLength(value)<=65536);
    return JSON.parse(value);
  }

  // Keep the initial Core pins apart from the response to the later selection.
  const opened=await request('source');
  const ref=sourceRef(opened.ref,opened.ref.snapshot.project_id);
  const original={anchor:{line:8,character:27},active:{line:8,character:17}};
  const selection={...opened.pins,original,visible_bom:false};
  let target;
  const text=sourceText(opened.source,ref,handle=>{
    target=index.attachment(ref,handle,{...original.active,visible_bom:false});
  });
  assert.equal(target.line,1);
  assert.equal(target.character,4);
  assert.deepEqual(target.candidates,['AddIn.Route.Fast','AddIn.Route.Standard']);
  const current={anchor:{line:target.line,character:target.character},
    active:{line:target.line,character:target.character+target.keyword.length}};
  const {source,report}=await request('compare');
  assert.equal(reportDigest(report),selection.report_sha256);
  const project=(options=selection,response=report,reference=ref)=>{
    let result;
    assert.equal(sourceText(source,ref,handle=>{
      result=index.ownedReview(reference,handle,options,response);
    }),text);
    return result;
  };
  const answer=project();
  assert.deepEqual(answer.target,target);
  assert.deepEqual(answer.explanation,report.explanation);
  assert.equal(answer.explanation.partial,true);
  assert.equal(answer.explanation.limitations.length,2);
  assert.equal(answer.runtime_observed,false);
  assert.equal(answer.call_to_export_confirmed,false);

  // Exercise failures on the actual response, outside the timed Core pairs.
  const mismatch={message:'WORKBENCH_BINDING_MISMATCH'};
  for (const change of [
    {previous_snapshot:ref.snapshot.snapshot_id}, {review_id:'0'.repeat(64)},
    {report_sha256:'0'.repeat(64)}, {visible_bom:true},
    {original:{...original,active:{line:8,character:5}}},
    {original:{...original,anchor:{line:8,character:200}}}
  ]) assert.throws(()=>project({...selection,...change}),mismatch);
  for (const change of [
    {relative_path:'CommonModules/DeliveryProbe/Ext/Module.bsl'}, {layer_id:'other'},
    {snapshot:{...ref.snapshot,snapshot_id:opened.pins.previous_snapshot,manifest_hash:opened.pins.previous_snapshot}}
  ]) assert.throws(()=>project(selection,report,{...ref,...change}),{message:'SOURCE_REF_MISMATCH'});
  // A changed presentation alone must break the original pin.
  const {callsite,explanation,template_declaration}=report;
  assert.throws(()=>project(selection,{...report,explanation:{...explanation,location:explanation.changed}}),mismatch);
  // Recompute the pin for each inconsistent response to reach the WASM checks.
  const [changed,identical]=report.comparison;
  for (const change of [
    {old:report.new,new:report.old}, {review_id:'0'.repeat(64)}, {runtime_observed:true},
    {analyzer_started:true}, {call_to_export_confirmed:true}, {project_id:'other'},
    {template_declaration:{...template_declaration,payload_verified:false}},
    {callsite:{...callsite,column:5}}, {callsite:{...callsite,confirmed:true}},
    {callsite:{...callsite,candidates:[...callsite.candidates].reverse()}},
    {callsite:{...callsite,attachment:{...callsite.attachment,line:3}}},
    {comparison:[identical,changed]},
    {comparison:[changed,{...identical,diff_id:'0'.repeat(64)}]},
    {comparison:[changed,{...identical,partial_codes:[]}]},
    {comparison:[changed,{...identical,partial_causes:0}]},
    {comparison:[changed,{...identical,inferred:changed.inferred}]},
    {explanation:{...explanation,changed:explanation.identical}},
    {explanation:{...explanation,partial:false}},
    {explanation:{...explanation,limitations:explanation.limitations.slice(1)}}
  ]) {
    const invalid={...report,...change};
    const report_sha256=reportDigest(invalid);
    assert.notEqual(report_sha256,selection.report_sha256);
    assert.throws(()=>project({...selection,report_sha256},invalid),mismatch);
  }

  const back=await request('return');
  assert.throws(()=>sourceText(back.source,ref,handle=>index.attachmentReturn(ref,handle,{
    original,current:{...current,active:{...current.active,character:current.active.character-1}},visible_bom:false
  })),mismatch);
  let restored;
  assert.equal(sourceText(back.source,ref,handle=>{
    restored=index.attachmentReturn(ref,handle,{original,current,visible_bom:false});
    assert.throws(()=>index.ownedReview(ref,handle,selection,report),{message:'INVALID_SOURCE_TRANSFER'});
  }),text);
  assert.deepEqual(restored,original);
  assert(restored.anchor.character>restored.active.character);

  const denied=await request('reopen');
  assert.deepEqual(denied,{review:'PROJECT_FORBIDDEN',source:'PROJECT_FORBIDDEN'});
  assert((await frames.next()).done);
  process.stdout.write(JSON.stringify({
    schema:1,scope:'owned-delivery-companion-wasm-linux-x86_64',wasm_sha256,
    projection_sha256:reportDigest({answer,restored}),
    review_id:answer.review_id,source_sha256:ref.raw_sha256,
    old_snapshot:report.old.snapshot,new_snapshot:report.new.snapshot,
    call_line:restored.active.line+1,attachment_line:target.line+1,
    candidates:target.candidates.length,limitations:answer.explanation.limitations.length,
    partial:answer.explanation.partial,selection_restored:true,revoked:denied
  })+'\n');
}

// Never print partially verified input, assertion operands or source text.
run().catch(()=>{
  process.stderr.write('OWNED_COMPANION_CHECK_FAILED '+stage+'\n');
  process.exitCode=1;
  process.stdin.destroy();
});
