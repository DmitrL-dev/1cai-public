'use strict';
// Only transport. The Core adapter verifies the selected source on every open.
// No workspace-controlled path, host imports, filesystem or WASI in the engine.
const fs = require('node:fs/promises');
const path = require('node:path');
const {createHash} = require('node:crypto');
const {isDeepStrictEqual} = require('node:util');
const {takeSource} = require('./core.cjs');

async function pinned(root, name, expected, limit) {
  const target = path.join(root, name);
  if (!(await fs.lstat(target)).isFile()) throw new Error('INVALID_WORKBENCH_RUNTIME');
  const file = await fs.open(target, 'r');
  let bytes;
  try {
    const stat = await file.stat();
    if (!stat.isFile() || !stat.size || stat.size > limit) throw new Error('INVALID_WORKBENCH_RUNTIME');
    bytes = Buffer.alloc(stat.size + 1);
    const read = await file.read(bytes, 0, bytes.length, 0);
    if (read.bytesRead !== stat.size) throw new Error('INVALID_WORKBENCH_RUNTIME');
    bytes = bytes.subarray(0, stat.size);
  } finally { await file.close(); }
  if (createHash('sha256').update(bytes).digest('hex') !== expected) throw new Error('WORKBENCH_HASH_MISMATCH');
  return bytes;
}

async function loadIndex(root, expected, observationHash, debug, {ownedWindows=false}={}) {
  if (ownedWindows!==false && (ownedWindows!==true || process.platform!=='win32' || process.arch!=='x64' ||
      observationHash!==undefined || debug!==undefined)) throw new Error('INVALID_WORKBENCH_RUNTIME');
  const bytes = await pinned(root, 'workbench.wasm', expected, 4 * 1024 * 1024);
  const module = await WebAssembly.compile(bytes);
  if (WebAssembly.Module.imports(module).length) throw new Error('INVALID_WORKBENCH_RUNTIME');
  let wasm, replies, scans = 0, hits = 0;
  function clear() {
    replies = new WeakMap();
    wasm = new WebAssembly.Instance(module).exports;
    if (!(wasm.memory instanceof WebAssembly.Memory) ||
        !['reserve','run','result_ptr'].every(k => typeof wasm[k] === 'function')) throw new Error('INVALID_WORKBENCH_RUNTIME');
  }
  clear();
  if (observationHash && typeof wasm.compare_revision !== 'function') throw new Error('INVALID_WORKBENCH_RUNTIME');
  const observations = observationHash ? await pinned(root, 'workbench-observations.json', observationHash, 65536) : Buffer.alloc(0);
  if (debug && (!observationHash || typeof wasm.compare_breakpoints!=='function' ||
      typeof wasm.reserve_update!=='function')) throw new Error('WORKBENCH_RUNTIME_OUTDATED');
  const trace = debug ? await pinned(root,'workbench-debug.json',debug.sha256,65536) : null;
  function exchange(operation, header, payload, limit, reserve=wasm.reserve) {
    const meta = Buffer.from(JSON.stringify(header));
    if (meta.length > 32768) throw new Error('WORKBENCH_STATE_INVALID');
    const size = meta.length + payload.length;
    const ptr = reserve(size);
    if (!ptr) throw new Error('MODULE_INDEX_LIMIT');
    const dst = Buffer.from(wasm.memory.buffer, ptr, size);
    dst.set(meta);
    dst.set(payload, meta.length);
    const len = operation(meta.length);
    if (!len || len > limit) throw new Error('INVALID_WORKBENCH_REPLY');
    const buffer = Buffer.from(wasm.memory.buffer, wasm.result_ptr(), len);
    let result;
    try { result = JSON.parse(buffer.toString()); } finally { buffer.fill(0); }
    if (['WORKBENCH_STATE_INVALID','WORKBENCH_STATE_CONFLICT','WORKBENCH_BINDING_MISMATCH',
      'RUN_RECOVERY_INVALID','RUN_RECOVERY_MISMATCH','GIT_BASE_MISMATCH'].includes(result?.error)) throw new Error(result.error);
    return result;
  }
  function update(binding, base, current, upstream, resolution) {
    const texts = [base,current,upstream];
    if (texts.some(t=>typeof t!=='string' || Buffer.byteLength(t)>1048576)) throw new Error('BSL_UPDATE_LIMIT');
    const header = {...binding,sizes:texts.map(t=>Buffer.byteLength(t))};
    const resolving = resolution !== undefined;
    const decisions = resolving ? JSON.stringify(resolution) : '';
    if (typeof decisions !== 'string' || Buffer.byteLength(decisions)>16384) throw new Error('BSL_UPDATE_LIMIT');
    const bytes = Buffer.from(decisions+texts.join(''));
    const length = Buffer.byteLength(decisions);
    let result;
    try {
      result = resolving
        ? exchange(offset=>wasm.resolve_bsl_update(offset,length),header,bytes,7*1048576,wasm.reserve_resolution)
        : exchange(wasm.preview_bsl_update,header,bytes,7*1048576,wasm.reserve_update);
    }
    finally { bytes.fill(0); }
    if (/^BSL_UPDATE_(INVALID|MISMATCH|IDENTITY_CHANGED|LIMIT|FORMAT|LAYOUT|DECISION|STALE_DECISION)$/.test(result?.error))
      throw new Error(result.error);
    const {plan,candidate} = result ?? {};
    const sha = text=>createHash('sha256').update(text).digest('hex');
    const {plan_id,...body} = plan ?? {};
    const scope = resolving?'bsl-body-resolution-v1':'bsl-body-preview-v1';
    if (plan?.schema!==1 || plan.scope!==scope || plan.write_allowed!==false ||
        (resolving && (plan.status!=='preview' || !isDeepStrictEqual(plan.resolution,resolution))) ||
        plan.live_verified!==false || plan.ancestry_verified!==false ||
        !isDeepStrictEqual(plan.inputs,header) || sha(JSON.stringify(body))!==plan_id ||
        !(plan.status==='conflict' ? candidate===undefined && plan.conflicts?.length>0 :
          plan.status==='preview' && Array.isArray(plan.changes) && typeof candidate==='string' &&
          sha(candidate)===plan.candidate_sha256)) throw new Error('INVALID_WORKBENCH_REPLY');
    return result;
  }
  function attachmentTarget(result) {
    if (result===null) return null;
    if (result?.error) throw new Error(result.error);
    if (result?.confirmed!==false || ![result.line,result.character].every(n=>Number.isSafeInteger(n)&&n>=0) ||
        !Array.isArray(result.candidates) || ![1,2].includes(result.candidates.length) ||
        ![result.keyword,result.template,result.alias,...result.candidates].every(
          v=>typeof v==='string' && v.length>0 && v.length<=1024 && !/[\p{Cc}\p{Cf}]/u.test(v)))
      throw new Error('INVALID_WORKBENCH_REPLY');
    return result;
  }
  function compareRevision(selection) {
    const bound = typeof wasm.revision_receipt_schema === 'function' && wasm.revision_receipt_schema() === 2;
    const inventory = typeof wasm.retained_source_set_schema === 'function' && wasm.retained_source_set_schema()===1;
    let input = selection;
    if (!bound || (!inventory && selection.source_set)) {
      input = {...selection};
      delete input.source_set;
      if (!bound) {
        delete input.proposal_content_id;
        delete input.snapshot_input_id;
      }
    }
    const result = exchange(wasm.compare_revision, input, observations, 40*1024);
    if (!bound && selection.draft && observations.length &&
        !['stale','unobserved'].includes(result?.build))
      throw new Error('WORKBENCH_RUNTIME_OUTDATED');
    if (result?.schema !== 1 || result.live_verified !== false || typeof result.receipts_match !== 'boolean' ||
        (bound && selection.draft && result.receipts_match && result.receipt_binding !== 'matched') ||
        (input.source_set && (!isDeepStrictEqual(result.source_set,input.source_set) ||
          !/^[a-f0-9]{64}$/.test(result.build_inputs_id))) ||
        (result.receipts_match && ['different','unverified'].includes(result.build_inputs_binding)) ||
        (result.module_input_id !== undefined && !/^[a-f0-9]{64}$/.test(result.module_input_id)) ||
        !Array.isArray(result.reasons) || result.saved_sha256 !== (selection.draft?.sha256 ?? selection.source_ref.raw_sha256))
      throw new Error('INVALID_WORKBENCH_REPLY');
    Object.freeze(result.reasons);
    if (result.source_set) Object.freeze(result.source_set);
    return Object.freeze(result);
  }
  function withSources(texts,frames,sendBytes) {
    if (texts.some(s=>typeof s!=='string'||Buffer.byteLength(s)>1048576)) throw new Error('WORKBENCH_STATE_INVALID');
    const bytes=Buffer.alloc(texts.reduce((n,s)=>n+Buffer.byteLength(s),frames.reduce((n,f)=>n+f.length,0)));
    try {
      let start=0;
      for (const frame of frames) start+=frame.copy(bytes,start);
      for (const text of texts) start+=bytes.write(text,start);
      return sendBytes(bytes);
    } finally { bytes.fill(0); }
  }
  function discardPlan(request, saved) {
    if (typeof saved!=='string' || /[\ud800-\udfff]/u.test(saved)) throw new Error('DOCUMENT_NOT_UTF8');
    const plan=withSources([saved],[],bytes=>exchange(wasm.workbench_discard_plan,request,bytes,1024));
    const {selection,expected}=request;
    const digest=selection.draft?.sha256 ?? selection.source_ref.raw_sha256;
    if (plan?.schema!==1 || plan.scope!=='working-buffer-only' || plan.write_allowed!==false ||
        typeof plan.plan_id!=='string' || !/^[a-f0-9]{64}$/.test(plan.plan_id) ||
        plan.revision!==(selection.draft?.revision ?? 0) || plan.bom!==saved.startsWith('\ufeff') ||
        plan.saved_sha256!==digest || digest!==selection.working.disk_sha256 ||
        plan.confirmed!==(expected!==undefined) || (plan.confirmed && expected!==plan.plan_id))
      throw new Error('INVALID_WORKBENCH_REPLY');
    return Object.freeze(plan);
  }
  function compareBreakpoints(selection,verification,original,saved) {
    const result=withSources(selection.draft?[original,saved]:[original],[observations,trace],bytes=>
      exchange(offset=>wasm.compare_breakpoints(offset,observations.length,trace.length),
        {selection,verification,target:debug.target},bytes,32768,wasm.reserve_update));
    if (result?.schema!==1 || result.scope!=='breakpoint-replay-v1' ||
        result.write_allowed!==false || result.live_verified!==false ||
        !isDeepStrictEqual(result.target,debug.target) ||
        result.saved_sha256!==(selection.draft?.sha256??selection.source_ref.raw_sha256) ||
        ![result.module_input_id,result.build_inputs_id,result.execution_id].every(id=>/^[a-f0-9]{64}$/.test(id)) ||
        !Array.isArray(result.reasons) || !Array.isArray(result.points) ||
        result.points.length<1 || result.points.length>64) throw new Error('INVALID_WORKBENCH_REPLY');
    for (const row of result.points) {
      if (!['pending','bound','rejected','stale'].includes(row?.state) || !row.requested ||
          (row.state==='bound')!==!!row.resolved || (result.mismatch && row.state!=='stale'))
        throw new Error('INVALID_WORKBENCH_REPLY');
      Object.freeze(row.requested);
      if (row.resolved) Object.freeze(row.resolved);
      Object.freeze(row);
    }
    for (const value of [result.target,result.observed_target,result.points,result.reasons]) Object.freeze(value);
    return Object.freeze(result);
  }
  function verifyRetainedInputs(selection,verification,original,saved) {
    const texts=selection.draft?[original,saved]:[original];
    const result=withSources(texts,[],bytes=>
      exchange(wasm.verify_retained_inputs,{selection,verification},bytes,8192,wasm.reserve_update));
    if (result?.schema!==1 || result.scope!=='retained-input-verification-v1' ||
        result.write_allowed!==false || result.live_verified!==false ||
        !isDeepStrictEqual(result.verification,verification) ||
        result.selected_snapshot!==selection.source_ref.snapshot.snapshot_id ||
        result.saved_sha256!==(selection.draft?.sha256??selection.source_ref.raw_sha256) ||
        result.saved_bytes!==selection.source_set.other_bytes+Buffer.byteLength(texts.at(-1)) ||
        ![result.module_input_id,result.build_inputs_id].every(id=>/^[a-f0-9]{64}$/.test(id)))
      throw new Error('INVALID_WORKBENCH_REPLY');
    Object.freeze(result.verification);
    return Object.freeze(result);
  }
  function compareRetainedInputs(selection,target) {
    const bytes=Buffer.from(JSON.stringify(target));
    if (bytes.length>32768) throw new Error('WORKBENCH_STATE_INVALID');
    const result=exchange(wasm.compare_retained_inputs,selection,bytes,8192);
    if (result?.schema!==1 || result.scope!=='retained-input-comparison-v1' || result.write_allowed!==false ||
        result.live_verified!==false || !isDeepStrictEqual(result.head,target.head) ||
        result.selected_snapshot!==selection.source_ref.snapshot.snapshot_id ||
        result.saved_sha256!==(selection.draft?.sha256??selection.source_ref.raw_sha256) ||
        result.head_sha256!==target.source_ref.raw_sha256 ||
        ![result.selected_inputs_id,result.head_inputs_id].every(id=>/^[a-f0-9]{64}$/.test(id)) ||
        !['inputs_match','module_matches','descriptors_match','other_files_match','object_matches','same_snapshot',
          'save_unresolved'].every(name=>typeof result[name]==='boolean')) throw new Error('INVALID_WORKBENCH_REPLY');
    return Object.freeze(result);
  }
  function send(meta, text, digest, form = false) {
    const hashed = digest !== undefined && typeof wasm.run_hashed === 'function';
    const offset = meta.length + (hashed ? 32 : 1);
    const size = text === undefined ? meta.length : offset + Buffer.byteLength(text);
    const ptr = wasm.reserve(size);
    if (!ptr) throw new Error('MODULE_INDEX_LIMIT');
    const dst = Buffer.from(wasm.memory.buffer, ptr, size);
    dst.set(meta);
    if (text !== undefined) {
      if (Buffer.isBuffer(text)) dst.set(text, offset);
      else dst.write(text, offset);
      // Native transport checksum. Never trust a digest from the source ref
      // as proof of the bytes we actually transferred.
      if (hashed) dst.set(digest, meta.length);
      else dst[meta.length] = 0;
    }
    const len = form ? wasm.run_edt(meta.length) : hashed ? wasm.run_hashed(meta.length) : wasm.run(meta.length);
    if (len > (form ? 256*1024 : 256)) throw new Error('INVALID_WORKBENCH_REPLY');
    return JSON.parse(Buffer.from(wasm.memory.buffer, wasm.result_ptr(), len).toString());
  }
  return Object.freeze({
    clear,
    operation: typeof wasm.run_operation !== 'function' ? undefined : (command, request) =>
      exchange(wasm.run_operation, command, request, 2048),
    storage: typeof wasm.workbench_storage !== 'function' ? undefined : (op, workspace, payload) =>
      exchange(wasm.workbench_storage, {op, workspace}, payload, 40*1024),
    storageVersion: typeof wasm.workbench_version !== 'function' ? undefined : (header, payload) =>
      exchange(wasm.workbench_version, header, payload, 128).version,
    initialSource: typeof wasm.workbench_initial_source !== 'function' ? undefined : choice => {
      const {direct}=exchange(wasm.workbench_initial_source,choice,Buffer.alloc(0),128);
      if (typeof direct!=='boolean') throw new Error('INVALID_WORKBENCH_REPLY');
      return direct;
    },
    repeatSource: typeof wasm.workbench_repeat_source !== 'function' ? undefined : (opened,saved) => {
      const {repeated}=exchange(wasm.workbench_repeat_source,[opened,saved],Buffer.alloc(0),128);
      if (typeof repeated!=='boolean') throw new Error('INVALID_WORKBENCH_REPLY');
      return repeated;
    },
    reuseSource: typeof wasm.workbench_reuse_source !== 'function' ? undefined : state => {
      const {reuse}=exchange(wasm.workbench_reuse_source,state,Buffer.alloc(0),128);
      if (typeof reuse!=='boolean') throw new Error('INVALID_WORKBENCH_REPLY');
      return reuse;
    },
    beforeDraft: typeof wasm.workbench_before_draft !== 'function' ? undefined : state => {
      const {wait_ms}=exchange(wasm.workbench_before_draft,state,Buffer.alloc(0),128);
      if (![null,0,200,1100].includes(wait_ms)) throw new Error('INVALID_WORKBENCH_REPLY');
      return wait_ms;
    },
    layoutOverlap: typeof wasm.workbench_layout_overlap !== 'function' || wasm.workbench_layout_schema?.()!==2 ?
      undefined : state => {
      const {overlap_ms}=exchange(wasm.workbench_layout_overlap,state,Buffer.alloc(0),256);
      if (!Number.isSafeInteger(overlap_ms) || overlap_ms<0 || overlap_ms>900 ||
          overlap_ms*1000>state.read_us) throw new Error('INVALID_WORKBENCH_REPLY');
      return overlap_ms;
    },
    beforeShow: typeof wasm.workbench_before_show !== 'function' ? undefined : state => {
      const reply=exchange(wasm.workbench_before_show,state,Buffer.alloc(0),128);
      if (['WORKBENCH_FOCUS_ELSEWHERE','WORKBENCH_FOCUS_UNAVAILABLE'].includes(reply?.error))
        throw new Error(reply.error);
      if (!Number.isSafeInteger(reply?.wait_ms) || reply.wait_ms<0 || reply.wait_ms>2500)
        throw new Error('INVALID_WORKBENCH_REPLY');
      return reply.wait_ms;
    },
    waitForFocus: typeof wasm.workbench_wait_for_focus !== 'function' ? undefined : state => {
      const {wait}=exchange(wasm.workbench_wait_for_focus,state,Buffer.alloc(0),128);
      if (typeof wait!=='boolean') throw new Error('INVALID_WORKBENCH_REPLY');
      return wait;
    },
    restoreFocus: typeof wasm.workbench_restore_focus !== 'function' ? undefined : state => {
      const {decision}=exchange(wasm.workbench_restore_focus,state,Buffer.alloc(0),128);
      if (!['activate','WORKBENCH_MODEL_CHANGED','WORKBENCH_FOCUS_ELSEWHERE','WORKBENCH_NOT_VISIBLE',
        'WORKBENCH_FOCUS_UNCONFIRMED','WORKBENCH_FOCUS_UNAVAILABLE'].includes(decision))
        throw new Error('INVALID_WORKBENCH_REPLY');
      return decision;
    },
    readRefused: typeof wasm.workbench_read_refused !== 'function' ? undefined : (command,code) => {
      const {refused} = exchange(wasm.workbench_read_refused,[command,code],Buffer.alloc(0),128);
      if (typeof refused !== 'boolean') throw new Error('INVALID_WORKBENCH_REPLY');
      return refused;
    },
    discardPlan: typeof wasm.workbench_discard_plan==='function' ? discardPlan : undefined,
    compareRevision: typeof wasm.compare_revision === 'function' ? compareRevision : undefined,
    compareBreakpoints: trace ? compareBreakpoints : undefined,
    compareRetainedInputs: typeof wasm.compare_retained_inputs === 'function' ? compareRetainedInputs : undefined,
    verifyRetainedInputs: typeof wasm.verify_retained_inputs === 'function' && typeof wasm.reserve_update === 'function'
      ? verifyRetainedInputs : undefined,
    correlateGitFiles: typeof wasm.correlate_git_files === 'function' ? (request,observation) =>
      exchange(wasm.correlate_git_files,request,Buffer.from(JSON.stringify(observation)),1024*1024) : undefined,
    navigateGitFiles: typeof wasm.navigate_git_files === 'function' ? (query,observation,return_to) => {
      const result=exchange(wasm.navigate_git_files,{query,return_to},Buffer.from(JSON.stringify(observation)),1024*1024);
      if (result?.error==='GIT_PLAN_SELECTION_MISMATCH') throw new Error(result.error);
      const row=query.module ? result?.token?.index : result?.index;
      if (!Number.isInteger(row) || row<0 || row>=128 || !Array.isArray(result?.correlation?.items) ||
          row>=result.correlation.items.length || result.correlation.write_allowed!==false ||
          (query.module && !/^[0-9a-f]{64}$/.test(result.token.stamp)))
        throw new Error('INVALID_WORKBENCH_REPLY');
      return result;
    } : undefined,
    correlateGitBase: typeof wasm.correlate_git_base === 'function' ? (request,observation,plan) => {
      const bytes=Buffer.from(JSON.stringify(observation));
      const payload=plan ? Buffer.concat([bytes,Buffer.from(JSON.stringify(plan))]) : bytes;
      return exchange(offset=>wasm.correlate_git_base(offset,bytes.length),request,payload,4096);
    } : undefined,
    previewBslUpdate: typeof wasm.preview_bsl_update === 'function' && typeof wasm.reserve_update === 'function'
      ? (binding,base,current,upstream)=>update(binding,base,current,upstream) : undefined,
    resolveBslUpdate: typeof wasm.resolve_bsl_update === 'function' && typeof wasm.reserve_resolution === 'function'
      ? (binding,base,current,upstream,decisions)=>update(binding,base,current,upstream,decisions ?? null) : undefined,
    attachmentReturn: typeof wasm.workbench_attachment_return !== 'function' ? undefined : (ref,input,request) => {
      const {bytes}=takeSource(input,ref);
      if (bytes.length>1048576) throw new Error('MODULE_INDEX_LIMIT');
      const result=exchange(wasm.workbench_attachment_return,{...request,sha256:ref.raw_sha256},bytes,512);
      if (!result || !isDeepStrictEqual(result,request.original)) throw new Error('INVALID_WORKBENCH_REPLY');
      return result;
    },
    attachment: typeof wasm.workbench_attachment !== 'function' ? undefined : (ref,input,position) => {
      const {bytes}=takeSource(input,ref);
      if (bytes.length>1048576) throw new Error('MODULE_INDEX_LIMIT');
      return attachmentTarget(exchange(wasm.workbench_attachment,{...position,sha256:ref.raw_sha256},bytes,8192));
    },
    // The ordinary Windows client never opts in to the private review channel.
    ...((process.platform==='linux' || ownedWindows) && process.arch==='x64' && typeof wasm.workbench_owned_review==='function' ? {
      ownedReview(ref,input,request,report) {
        const {bytes}=takeSource(input,ref);
        if (bytes.length>1048576) throw new Error('MODULE_INDEX_LIMIT');
        const result=exchange(wasm.workbench_owned_review,{...request,source_ref:ref,report},bytes,8192);
        if (result?.review_id!==request.review_id || result.runtime_observed!==false ||
            result.call_to_export_confirmed!==false || !attachmentTarget(result.target) ||
            !isDeepStrictEqual(result.explanation,report.explanation))
          throw new Error('INVALID_WORKBENCH_REPLY');
        return result;
      }
    } : {}),
    attachmentEdit: typeof wasm.workbench_attachment_edit !== 'function' ? undefined : (request,text) => {
      if (typeof text!=='string' || text.length>1048576 || Buffer.byteLength(text)>1048576)
        throw new Error('MODULE_INDEX_LIMIT');
      if (/[\ud800-\udfff]/u.test(text)) throw new Error('DOCUMENT_NOT_UTF8');
      const bytes=Buffer.from(text);
      try {
        const result=exchange(wasm.workbench_attachment_edit,request,bytes,8192);
        if (result?.error) throw new Error(result.error);
        if (request.back) {
          if (!isDeepStrictEqual(result,request.original)) throw new Error('INVALID_WORKBENCH_REPLY');
          return result;
        }
        if (result!==null && !/^[a-f0-9]{64}$/.test(result?.edit_mark)) throw new Error('INVALID_WORKBENCH_REPLY');
        return attachmentTarget(result);
      } finally { bytes.fill(0); }
    },
    edtHandlers: typeof wasm.run_edt !== 'function' ? undefined : (owner, form, module, input) => {
      const {bytes} = takeSource(input, form);
      const result = send(Buffer.from(JSON.stringify({owner, form, module})), bytes, undefined, true);
      if (result.error) throw new Error(result.error);
      if (!Array.isArray(result.events) || result.events.length > 200 ||
          result.events.some(name=>typeof name !== 'string' || !name || [...name].length > 256) ||
          typeof result.truncated !== 'boolean') throw new Error('INVALID_WORKBENCH_REPLY');
      return Object.freeze({events:Object.freeze(result.events), truncated:result.truncated});
    },
    resetHandles() { replies = new WeakMap(); },
    stats: () => ({scans, hits}),
    locate(ref, input, handler, binding) {
      const transfer = typeof input === 'string' ? null : takeSource(input, ref);
      // Only reuse an immutable Rust answer for the same live tree handle.
      // New handles always pass through the Rust snapshot and digest checks.
      const last = replies.get(ref);
      if (last && last.binding === binding && last.handler === handler) {
        hits++;
        return last.line;
      }
      const meta = Buffer.from(JSON.stringify({...binding, module:ref, handler}));
      // A legacy module still verifies its own bytes. New modules compare
      // the actual digest from Core's decoder to the selected module in Rust.
      let result = transfer && typeof wasm.run_hashed === 'function'
        ? send(meta, transfer.bytes, transfer.actual) : send(meta);
      if (result.error === 'NEED_SOURCE') result = send(meta, transfer?.bytes ?? input);
      if (result.error) throw new Error(result.error);
      if (!Number.isSafeInteger(result.line) || result.line < 0 || typeof result.scanned !== 'boolean')
        throw new Error('INVALID_WORKBENCH_REPLY');
      if (result.scanned) scans++; else hits++;
      if (Object.isFrozen(ref) && Object.isFrozen(ref.snapshot) && Object.isFrozen(binding) &&
          Object.isFrozen(binding.events) && Object.isFrozen(binding.owner) && Object.isFrozen(binding.form) &&
          Object.isFrozen(binding.owner.snapshot) && Object.isFrozen(binding.form.snapshot)) {
        replies.set(ref, {binding, handler, line:result.line});
      }
      return result.line;
    },
  });
}
module.exports = {loadIndex};
