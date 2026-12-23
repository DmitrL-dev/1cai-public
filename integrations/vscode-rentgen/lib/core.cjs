'use strict';
const {NATIVE_CORE_VERSIONS,PROFILE_CORE_VERSIONS,SEMANTIC_CORE_VERSIONS}=require('./core-versions.cjs');
const { createHash } = require('node:crypto');
const { isDeepStrictEqual } = require('node:util');
const { win32 } = require('node:path');
const {PROFILE,validateBsl}=require('./bsl-result.cjs');
const {validateProfiles,validateTests,validateQualification}=require('./tests-result.cjs');

const MAX_BYTES = 1048576;
const MAX_OUTPUT = 2097152 + 1; // CLI envelope limit plus newline
const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const hash = /^[0-9a-f]{64}$/;
const controls = /[\p{Cc}\p{Cf}\p{Cs}]/u;
const utf8 = bytes => new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes);
function requireValue(condition, code = 'INVALID_CORE_RESPONSE') {
  if (!condition) throw new Error(code);
}
function requireCompileTicket(ticket) {
  requireValue(ticket?.schema===1 && uuid.test(ticket.draft_id) && uuid.test(ticket.operation_id) &&
    Number.isSafeInteger(ticket.revision) && ticket.revision>0 && hash.test(ticket.binding_id),
    'PLATFORM_REQUEST_INVALID');
}
function freeze(value) {
  if (value && typeof value === 'object') {
    Object.values(value).forEach(freeze);
    Object.freeze(value);
  }
  return value;
}
function snapshot(value, project) {
  requireValue(value?.project_id === project, 'PROJECT_MISMATCH');
  requireValue(hash.test(value.snapshot_id) && value.manifest_hash === value.snapshot_id);
  return Object.freeze({ project_id: project, snapshot_id: value.snapshot_id, manifest_hash: value.manifest_hash });
}
function sourceRef(value, project) {
  const selected = snapshot(value?.snapshot, project);
  requireValue(typeof value.layer_id === 'string' && value.layer_id.length > 0 &&
    value.layer_id.length <= 256 && !controls.test(value.layer_id));
  requireValue(typeof value.relative_path === 'string' && value.relative_path.length <= 4096 &&
    !controls.test(value.relative_path) && !value.relative_path.includes('\\') &&
    value.relative_path.split('/').every(part => part && part !== '.' && part !== '..'));
  requireValue(hash.test(value.raw_sha256));
  return Object.freeze({ snapshot: selected, layer_id: value.layer_id, relative_path: value.relative_path, raw_sha256: value.raw_sha256 });
}
function sameRef(left, right, project) {
  requireValue(JSON.stringify(sourceRef(left, project)) === JSON.stringify(sourceRef(right, project)), 'SOURCE_REF_MISMATCH');
}
// Validate the native page before offering any of its source references.
// A hint belongs to the same form and has no navigation binding.
function checkUnlinked(row, selected) {
  const positive = n => Number.isSafeInteger(n) && n > 0;
  const {path, name, module, module_sha256, evidence, unresolved, hint_line} = row;
  const edt = path.endsWith('/Form.form');
  requireValue(row.kind === 'handler' && row.line === null && row.column === undefined &&
    typeof name === 'string' && name.trim() && !controls.test(name) &&
    positive(row.event_ordinal) && row.event_ordinal <= (edt ? 200 : 4096) &&
    positive(row.form_line) && (edt || path.endsWith('/Ext/Form.xml')));
  const [layer_id,...parts] = path.split('/');
  const checkRef = (file,raw_sha256) => {
    requireValue(typeof file === 'string' && file.startsWith(layer_id+'/') &&
      typeof raw_sha256 === 'string' && hash.test(raw_sha256));
    sourceRef({snapshot:selected, layer_id, relative_path:file.slice(layer_id.length+1), raw_sha256},
      selected.project_id);
  };
  requireValue(parts.length > 1);
  checkRef(path,row.sha256);
  if (unresolved === 'OWNER_NOT_FOUND') requireValue(row.owner === null && row.owner_sha256 === null);
  else checkRef(row.owner,row.owner_sha256);
  if (module === null) {
    requireValue(module_sha256 === null && ['MODULE_NOT_FOUND','OWNER_NOT_FOUND'].includes(unresolved));
  } else {
    checkRef(module,module_sha256);
    const expected = (edt ? path.slice(0,-'/Form.form'.length) : path.slice(0,-4)) + '/Module.bsl';
    requireValue(unresolved !== 'MODULE_NOT_FOUND' &&
      module.normalize('NFC').toUpperCase() === expected.normalize('NFC').toUpperCase());
  }
  if (unresolved === 'FORM_HANDLER_NOT_FOUND') {
    requireValue(evidence === 'NAME_ABSENT' ? hint_line === null :
      ['COMMENTED_DECLARATION','NAME_FRAGMENT','NAME_MENTION'].includes(evidence) && positive(hint_line));
  } else {
    requireValue(['OWNER_NOT_FOUND','MODULE_NOT_FOUND','AMBIGUOUS_FORM_HANDLER'].includes(unresolved) &&
      evidence === unresolved && hint_line === null);
  }
}
// A verified transfer exists only while the synchronous consumer is running.
// No extension arguments, JSON fields or caller-supplied digests are accepted.
const transfers = new WeakMap();
function takeSource(handle, ref) {
  const transfer = transfers.get(handle);
  if (!transfer) throw new Error('INVALID_SOURCE_TRANSFER');
  transfers.delete(handle);
  // The decoder has validated the canonical reference. A new UI handle must
  // name exactly the same snapshot, layer, path and bytes, including on hits.
  const from = transfer.ref;
  requireValue(from.raw_sha256 === ref?.raw_sha256 && from.layer_id === ref.layer_id &&
    from.relative_path === ref.relative_path && from.snapshot.project_id === ref.snapshot?.project_id &&
    from.snapshot.snapshot_id === ref.snapshot.snapshot_id && from.snapshot.manifest_hash === ref.snapshot.manifest_hash,
    'SOURCE_REF_MISMATCH');
  return transfer;
}
function decode(data, size, digest, onVerified, ref) {
  requireValue(Number.isSafeInteger(size) && size >= 0 && size <= MAX_BYTES, 'DOCUMENT_SIZE_LIMIT');
  requireValue(typeof data === 'string' && data.length <= 4 * Math.ceil(MAX_BYTES / 3) &&
    /^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(data));
  const bytes = Buffer.from(data, 'base64');
  requireValue(bytes.length === size && bytes.toString('base64') === data);
  const actual = createHash('sha256').update(bytes).digest();
  requireValue(hash.test(digest) && actual.toString('hex') === digest, 'CONTENT_HASH_MISMATCH');
  let text;
  try { text = utf8(bytes); } catch { throw new Error('DOCUMENT_NOT_UTF8'); }
  // Synchronous handoff before the editor can normalize BOM or newlines.
  if (onVerified) {
    const handle = Object.freeze({});
    transfers.set(handle, {bytes, actual, ref:Object.isFrozen(ref) && Object.isFrozen(ref.snapshot)
      ? ref : sourceRef(ref,ref.snapshot.project_id)});
    try { onVerified(handle); } finally { transfers.delete(handle); }
  }
  return text;
}
function sourceText(value, ref, onVerified) {
  sameRef(value?.ref, ref, ref.snapshot.project_id);
  requireValue(value.encoding === 'base64' && value.raw_sha256 === ref.raw_sha256);
  return decode(value.data, value.size_bytes, value.raw_sha256, onVerified, ref);
}
function receipt(value, project) {
  requireValue(value?.project_id === project, 'PROJECT_MISMATCH');
  requireValue(uuid.test(value.draft_id) && Number.isSafeInteger(value.revision) && value.revision > 0);
  requireValue(hash.test(value.proposal_content_id));
  sourceRef(value.source_ref, project);
  return value;
}
function draftTitle(value) {
  requireValue(typeof value === 'string' && value.trim() && [...value].length <= 240 &&
    Buffer.byteLength(value, 'utf8') <= 960 && !controls.test(value), 'INVALID_DRAFT_TITLE');
  return value;
}
function draftText(value, project, id, revision) {
  const saved = receipt(value?.receipt, project);
  const proposal = value.proposal;
  requireValue(saved.draft_id === id && saved.revision === revision, 'DRAFT_REVISION_MISMATCH');
  sameRef(proposal?.source_ref, saved.source_ref, project);
  requireValue(proposal.content_id === saved.proposal_content_id && proposal.original?.raw_sha256 === saved.source_ref.raw_sha256);
  const replacement = proposal.replacement;
  return decode(replacement?.base64, replacement?.size_bytes, replacement?.raw_sha256);
}
function profileConfig(value) {
  requireValue(value?.schema === 1 && PROFILE_CORE_VERSIONS.includes(value.core_version) && uuid.test(value.project_id), 'INVALID_EDITOR_PROFILE');
  for (const name of ['python', 'registry']) {
    requireValue(typeof value[name] === 'string' && win32.isAbsolute(value[name]) &&
      /^[A-Za-z]:\\/.test(value[name]) && !controls.test(value[name]), 'INVALID_EDITOR_PROFILE');
  }
  const context_tokens = Object.hasOwn(value, 'context_tokens') ? value.context_tokens : 32768;
  requireValue(Number.isInteger(context_tokens) && [8192, 16384, 32768].includes(context_tokens), 'INVALID_EDITOR_PROFILE');
  const runtime = {};
  if (Object.hasOwn(value, 'workbench_wasm_sha256')) {
    requireValue(typeof value.workbench_wasm_sha256 === 'string' && hash.test(value.workbench_wasm_sha256), 'INVALID_EDITOR_PROFILE');
    runtime.workbench_wasm_sha256 = value.workbench_wasm_sha256;
  }
  if (Object.hasOwn(value, 'workbench_navigation')) {
    requireValue(runtime.workbench_wasm_sha256 && value.workbench_navigation === 'durable-v1', 'INVALID_EDITOR_PROFILE');
    runtime.workbench_navigation = value.workbench_navigation;
  }
  if (Object.hasOwn(value, 'workbench_observations_sha256')) {
    requireValue(runtime.workbench_wasm_sha256 && typeof value.workbench_observations_sha256 === 'string' &&
      hash.test(value.workbench_observations_sha256), 'INVALID_EDITOR_PROFILE');
    runtime.workbench_observations_sha256 = value.workbench_observations_sha256;
  }
  if (Object.hasOwn(value, 'workbench_database_id')) {
    const name = value.workbench_database_id;
    requireValue(runtime.workbench_observations_sha256 && typeof name === 'string' &&
      name.trim() && [...name].length <= 1024 && !controls.test(name), 'INVALID_EDITOR_PROFILE');
    runtime.workbench_database_id = name;
  }
  if (Object.hasOwn(value, 'semantic')) {
    const pin = value.semantic;
    const local = path => typeof path === 'string' && /^[A-Za-z]:\\/.test(path) &&
      !controls.test(path) && win32.normalize(path) === path;
    requireValue(SEMANTIC_CORE_VERSIONS.includes(value.core_version) && local(pin?.module) &&
      win32.basename(pin.module) === '_rentgen_semantic.pyd' && local(pin.cache) &&
      (!Object.hasOwn(pin,'source_batch') || typeof pin.source_batch === 'boolean') &&
      (!Object.hasOwn(pin,'metadata_search') || typeof pin.metadata_search === 'boolean') &&
      (!Object.hasOwn(pin,'module_identity') || pin.module_identity === false ||
        (pin.module_identity === true && runtime.workbench_wasm_sha256)) &&
      (!Object.hasOwn(pin,'module_source') || pin.module_source === false ||
        (pin.module_source === true && pin.module_identity === true)) &&
      (!Object.hasOwn(pin,'compile_save') || pin.compile_save === false ||
        (pin.compile_save === true && pin.module_identity === true)) &&
      (!Object.hasOwn(pin,'text_search') || typeof pin.text_search === 'boolean') &&
      typeof pin.sha256 === 'string' && hash.test(pin.sha256), 'INVALID_EDITOR_PROFILE');
    const git = pin.git_base;
    if (Object.hasOwn(pin,'git_base')) {
      const path = p => local(p) && !/[%*?<>|":]/.test(p.slice(2)) && !/[. ](?:\\|$)/.test(p);
      requireValue(runtime.workbench_wasm_sha256 && git && !Array.isArray(git) &&
        Object.keys(git).sort().join(',') === 'executable,repository,sha256' &&
        path(git.repository) && path(git.executable) && win32.basename(git.executable).toLowerCase() === 'git.exe' &&
        typeof git.sha256 === 'string' && hash.test(git.sha256), 'INVALID_EDITOR_PROFILE');
    }
    runtime.semantic = Object.freeze({module:pin.module, sha256:pin.sha256, cache:pin.cache,
      ...(Object.hasOwn(pin,'git_base') ? {git_base:Object.freeze({...git})} : {}),
      ...(pin.module_identity === true ? {module_identity:true} : {}),
      ...(pin.compile_save === true ? {compile_save:true} : {}),
      ...(pin.module_source === true ? {module_source:true} : {}),
      ...(pin.metadata_search === true ? {metadata_search:true} : {}),
      ...(pin.text_search === true ? {text_search:true} : {}),
      ...(pin.source_batch === true ? {source_batch:true} : {})});
  }
  if (Object.hasOwn(value,'workbench_debug')) {
    const pin=value.workbench_debug, target=pin?.target;
    requireValue(runtime.semantic?.module_identity && runtime.workbench_database_id && pin &&
      Object.keys(pin).sort().join(',')==='sha256,target' && typeof pin.sha256==='string' &&
      hash.test(pin.sha256) && target &&
      Object.keys(target).sort().join(',')==='connection_id,process_instance_id,session_id' &&
      Object.values(target).every(id=>typeof id==='string' && uuid.test(id)), 'INVALID_EDITOR_PROFILE');
    runtime.workbench_debug=Object.freeze({sha256:pin.sha256,target:Object.freeze({...target})});
  }
  return Object.freeze({ ...runtime, schema: 1, core_version: value.core_version, python: value.python, registry: value.registry, project_id: value.project_id, context_tokens });
}
function indexedMetadata(page, config, selected, offset, layer, type) {
  const valid = condition => requireValue(condition, 'INVALID_METADATA_RESPONSE');
  const count = n => Number.isSafeInteger(n) && n >= 0;
  const text = (s,max) => typeof s === 'string' && s.length <= max && !controls.test(s);
  const scope = createHash('sha256').update('semantic-v1\0'+config.registry+'\0'+config.project_id).digest('hex');
  valid(page?.profile === 'metadata-descriptors-v1' && page.scope === scope && page.snapshot === selected.snapshot_id);
  valid(Array.isArray(page.layers) && page.layers.length > 0 && page.layers.length <= 64);
  const known = new Set(), partial = [];
  for (const item of page.layers) {
    valid(/^[a-z][a-z0-9_-]{0,63}$/.test(item?.layer_id) && !known.has(item.layer_id) &&
      (layer === null || item.layer_id === layer) && ['unknown','designer_xml','edt'].includes(item.declared));
    valid(count(item.candidates) && count(item.invalid) && count(item.objects) &&
      item.invalid + item.objects <= item.candidates);
    known.add(item.layer_id);
    if (item.reason !== null) {
      valid(['invalid_descriptor','edt_not_declared','format_mismatch','no_descriptors'].includes(item.reason));
      partial.push(item.layer_id);
    } else valid(item.invalid === 0 && item.candidates > 0);
  }
  valid(page.completeness === (partial.length ? 'partial' : 'supported_layer_inventory'));
  valid([page.total_matches,page.fields,page.duplicate_uuid_owners,page.scanned,page.reused].every(count));
  valid(page.total_matches <= page.layers.reduce((n,l)=>n+l.objects,0));
  valid(Array.isArray(page.rows) && page.rows.length <= 200 && offset+page.rows.length <= page.total_matches);
  valid(page.next_offset === null ? offset+page.rows.length === page.total_matches :
    page.rows.length > 0 && page.next_offset === offset+page.rows.length && page.next_offset < page.total_matches);
  const seen = new Set();
  const objects = page.rows.map(row=>{
    valid(row?.kind === 'metadata' && text(row.path,4353) && !seen.has(row.path) &&
      text(row.type,128) && text(row.name,1024) && row.name && (row.synonym===null || text(row.synonym,4096)) &&
      row.uuid_status === 'unverified' && typeof row.duplicate_uuid === 'boolean' &&
      (row.observed_uuid === null || text(row.observed_uuid,256)));
    if (type !== null) valid(row.type.toLowerCase() === type.toLowerCase());
    valid(['name','type','synonym','path','inventory','field','field_synonym'].includes(row.match) &&
      ['field','field_synonym'].includes(row.match) === (row.matched_field !== undefined));
    if (row.matched_synonym !== undefined) valid(['synonym','field_synonym'].includes(row.match) &&
      text(row.matched_synonym,4096) && row.matched_synonym);
    if (row.matched_field !== undefined) valid(text(row.matched_field?.name,1024) &&
      (row.matched_field.synonym===null || text(row.matched_field.synonym,4096)));
    const [layer_id,...parts] = row.path.split('/');
    valid(known.has(layer_id) && !partial.includes(layer_id) && /\.(xml|mdo)$/.test(row.path) &&
      typeof row.sha256 === 'string' && hash.test(row.sha256));
    seen.add(row.path);
    const ref = sourceRef({snapshot:selected,layer_id,relative_path:parts.join('/'),raw_sha256:row.sha256},config.project_id);
    return {...row,source_ref:ref};
  });
  return freeze({snapshot:selected,objects,returned:objects.length,total_matches:page.total_matches,
    completeness:page.completeness,truncated:page.next_offset !== null, next_offset:page.next_offset,
    index:{scanned:page.scanned,reused:page.reused,partial,duplicateOwners:page.duplicate_uuid_owners}});
}
function metadataEnvelope(value, selected, {objectRef = null, limit = 100, layer = null} = {}) {
  const valid = condition => requireValue(condition, 'INVALID_METADATA_RESPONSE');
  const text = (value, maximum, nullable = false) => valid(nullable && value === null ||
    typeof value === 'string' && value.length <= maximum && !controls.test(value));
  valid(value?.schema === 1 && value.identity_status === 'source_path_only');
  valid(JSON.stringify(snapshot(value.snapshot, selected.project_id)) === JSON.stringify(selected));
  valid(typeof value.truncated === 'boolean'); text(value.completeness, 128);
  valid(Array.isArray(value.parser_profiles) && value.parser_profiles.length <= 8);
  value.parser_profiles.forEach(item => text(item, 128));
  valid(Array.isArray(value.layers) && value.layers.length <= 64);
  const layers = new Set();
  for (const item of value.layers) {
    text(item.layer_id, 64); valid(!layers.has(item.layer_id)); layers.add(item.layer_id);
    valid(['supported', 'unsupported'].includes(item.status)); text(item.completeness, 128);
    if (layer !== null) valid(item.layer_id === layer);
  }
  valid(Array.isArray(value.source_refs) && value.source_refs.length <= 10000);
  const refKey = ref => {
    const normalized = sourceRef(ref, selected.project_id);
    valid(JSON.stringify(normalized.snapshot) === JSON.stringify(selected) && layers.has(normalized.layer_id));
    return JSON.stringify(normalized);
  };
  const verified = new Set(value.source_refs.map(refKey));
  const reference = ref => valid(verified.has(refKey(ref)));
  const preview = item => {
    valid(item && typeof item === 'object'); reference(item.source_ref);
    text(item.type, 128); text(item.name, 1024, true); text(item.synonym, 4096, true);
    valid(item.uuid_status === 'unverified'); text(item.observed_uuid, 128, true);
  };
  if (Object.hasOwn(value, 'objects')) {
    valid(Array.isArray(value.objects) && value.objects.length <= limit &&
      value.returned === value.objects.length && Number.isSafeInteger(value.total_matches) &&
      value.total_matches >= value.returned && value.total_matches <= 20000 &&
      value.truncated === (value.total_matches > value.returned));
    value.objects.forEach(item => {
      preview(item);
      if (Object.hasOwn(item, 'matched_field')) {
        valid(item.matched_field && typeof item.matched_field === 'object');
        text(item.matched_field.name, 1024, true);
        text(item.matched_field.synonym, 4096, true);
      }
    });
  }
  if (objectRef) {
    preview(value.object); sameRef(value.object.source_ref, objectRef, selected.project_id);
    if (value.object.form_documents !== undefined) {
      const forms = value.object.form_documents;
      valid(Array.isArray(forms?.items) && forms.items.length <= 200);
      for (const form of forms.items) {
        reference(form.source_ref);
        valid(form.source_ref.layer_id === objectRef.layer_id && form.root === 'Form');
        if (form.events === undefined) continue; // Earlier Core
        const events = form.events;
        valid(Array.isArray(events?.items) && events.items.length <= 200 &&
          Number.isSafeInteger(events.total) && events.total >= events.items.length &&
          events.truncated === (events.total > events.items.length));
        for (const name of events.items) {
          text(name, 256);
          valid(/^[\p{L}_][\p{L}\p{N}_]*$/u.test(name));
        }
      }
    }
    const modules = value.object.modules;
    valid(Array.isArray(modules?.items) && modules.items.length <= 200 &&
      Number.isSafeInteger(modules.total) && modules.total >= modules.items.length &&
      modules.total <= 20000 && modules.truncated === (modules.total > modules.items.length));
    for (const item of modules.items) {
      reference(item.source_ref); valid(item.source_ref.layer_id === objectRef.layer_id &&
        item.status === 'verified_bytes' && Number.isSafeInteger(item.size_bytes) &&
        item.size_bytes >= 0 && item.size_bytes <= 16 * 1024 * 1024);
    }
  }
  return value;
}
function moduleBinding(config,page,ref,onInput,verifyInputs=false) {
  const snapshot=ref.snapshot.snapshot_id, path=ref.layer_id+'/'+ref.relative_path;
  const scope = createHash('sha256').update('semantic-v1\0'+config.registry+'\0'+config.project_id).digest('hex');
  const identity = page?.identity;
  requireValue(page?.profile === 'module-identity-v1' && page.scope === scope &&
    page.snapshot === snapshot && page.coverage === 'partial' && page.materialization_allowed === false &&
    Number.isSafeInteger(page.scanned) && page.scanned > 0 &&
    Number.isSafeInteger(page.reused) && page.reused >= 0 &&
    Number.isSafeInteger(page.identities) && page.identities >= page.scanned+page.reused &&
    page.identities <= 20000 && identity?.project_id === config.project_id && identity.snapshot === snapshot &&
    identity.path === path && identity.sha256 === ref.raw_sha256,'SOURCE_REF_MISMATCH');
  const input=page.module_input_id;
  requireValue(input===undefined || (typeof input==='string' && hash.test(input)),'SOURCE_REF_MISMATCH');
  const set=page.source_set;
  requireValue(set===undefined || (input!==undefined && set?.schema===1 && set.scope==='retained-sources-v1' &&
    set.snapshot_input_id===input && typeof set.source_set_id==='string' && hash.test(set.source_set_id)),'SOURCE_REF_MISMATCH');
  if (verifyInputs) {
    requireValue(set && page.reused===0 && page.verification?.source_set_id===set.source_set_id,
      'RETAINED_INPUTS_UNAVAILABLE');
  }
  if (input!==undefined) onInput?.(input,set,verifyInputs?page.verification:undefined);
  // The revision WASM validates the typed owner, declaration and module route.
  return freeze(identity);
}
function createClient(config, { execute, trusted = () => true }) {
  config = profileConfig(config);
  const rejections = new Set();
  let tail = Promise.resolve(), pending = 0, disposed = false;
  const trust = () => requireValue(!disposed && trusted(), 'TRUST_REQUIRED');
  // Both startup consumers need the same unscoped OS capability response.
  // Share only an in-flight request. Later queries must contact Core again.
  let discovery;
  function capabilities() {
    trust();
    discovery ??= call('capabilities', [], false).finally(()=>{discovery=undefined;});
    return discovery;
  }
  async function call(command, args = [], scoped = true) {
    trust();
    requireValue(pending < 8, 'CLI_QUEUE_FULL');
    pending++;
    const request = tail.then(async () => {
      trust();
      const result = await execute(config.python, ['-I', '-m', 'rentgen_core', command,
        ...(scoped ? ['--registry', config.registry, '--project', config.project_id] : []), ...args]);
      trust();
      requireValue(Buffer.isBuffer(result.stdout) && result.stdout.length <= MAX_OUTPUT, 'CLI_OUTPUT_LIMIT');
      let envelope;
      try { envelope = JSON.parse(utf8(result.stdout)); } catch { throw new Error('INVALID_CLI_OUTPUT'); }
      if (result.code !== 0 || envelope?.error) {
        const code = envelope?.error?.code;
        const reason = typeof code === 'string' && /^[A-Z][A-Z0-9_]{1,80}$/.test(code) ? code : 'CLI_FAILED';
        // Invalidate before a new queued request can use the previous view.
        // Only the locally chosen command and bounded code cross this seam.
        if (scoped) for (const listener of rejections) {
          try { listener(command,reason); } catch { /* preserve the Core refusal */ }
        }
        throw new Error(reason);
      }
      requireValue(envelope && Object.hasOwn(envelope, 'result'), 'INVALID_CLI_OUTPUT');
      return freeze(envelope.result);
    });
    tail = request.catch(() => {}).finally(() => { pending--; });
    return request;
  }
  return Object.freeze({
    dispose() { disposed = true; rejections.clear(); },
    onDidRejectProject(listener) {
      trust();
      rejections.add(listener);
      return {dispose:() => rejections.delete(listener)};
    },
    semanticAvailable: !!config.semantic,
    textSearchAvailable: config.semantic?.text_search === true,
    sourceBatchAvailable: config.semantic?.source_batch === true,
    async gitBase(base, selected, pins, draft) {
      const pin = config.semantic, git = pin?.git_base;
      requireValue(git,'GIT_BASE_UNAVAILABLE');
      const first = snapshot(base, config.project_id), last = snapshot(selected, config.project_id);
      const {base_commit,tip_commit,draft_commit} = gitCommits(pins,draft!==undefined);
      requireValue(first.snapshot_id !== last.snapshot_id, 'GIT_BASE_SAME');
      if (draft!==undefined) requireValue(draft_commit && typeof draft?.draft_id==='string' &&
        uuid.test(draft.draft_id) && Number.isSafeInteger(draft.revision) && draft.revision>0, 'GIT_BASE_INVALID');
      const {git_base} = await call('snapshot-git-base', ['--base-snapshot',first.snapshot_id,
        '--snapshot',last.snapshot_id,'--base-commit',base_commit,'--tip-commit',tip_commit,
        ...(draft_commit?['--draft-commit',draft_commit,'--draft-id',draft.draft_id,'--revision',String(draft.revision)]:[]),
        '--repository',git.repository,'--git-executable',git.executable,'--git-sha256',git.sha256,
        '--semantic-module',pin.module,'--semantic-sha256',pin.sha256]);
      requireValue(git_base && typeof git_base === 'object' && !Array.isArray(git_base), 'GIT_BASE_MISMATCH');
      return git_base;
    },
    async gitFiles(current, incoming, selection, cursor, module) {
      const pin=config.semantic, git=pin?.git_base;
      requireValue(git,'GIT_BASE_UNAVAILABLE');
      const local=snapshot(current,config.project_id), head=snapshot(incoming,config.project_id);
      const {base_commit,current_commit,tip_commit,base_snapshot}=gitFilePins(selection);
      if (cursor!==undefined) requireValue(typeof cursor==='string' && /^[0-9a-f]{64}:[1-9][0-9]{0,4}$/.test(cursor),
        'GIT_PLAN_CURSOR_INVALID');
      const extra=[];
      if (module!==undefined) {
        const {path,plan_id,descriptor,follow_moves:follow,current_layer,upstream_layer}=gitModuleSelection(module);
        const option=descriptor?'--plan-descriptor=':follow?'--follow-plan-module=':'--plan-module=';
        extra.push(option+path,'--expect-plan-id',plan_id);
        if (current_layer!==undefined) extra.push('--current-module-layer='+current_layer);
        if (upstream_layer!==undefined) extra.push('--upstream-module-layer='+upstream_layer);
      }
      const observed=await call('snapshot-git-base', [
        '--base-snapshot',base_snapshot,'--current-snapshot',local.snapshot_id,'--snapshot',head.snapshot_id,
        '--base-commit',base_commit,'--current-commit',current_commit,'--tip-commit',tip_commit,
        ...(cursor===undefined?[]:['--plan-cursor',cursor]),
        ...extra,
        '--repository',git.repository,'--git-executable',git.executable,'--git-sha256',git.sha256,
        '--semantic-module',pin.module,'--semantic-sha256',pin.sha256]);
      const {git_base,module_review}=observed;
      requireValue(git_base && typeof git_base==='object' && !Array.isArray(git_base),'GIT_BASE_MISMATCH');
      if (module!==undefined) {
        requireValue(module_review && typeof module_review==='object' && !Array.isArray(module_review),'GIT_BASE_MISMATCH');
        return observed;
      }
      requireValue(module_review===undefined,'GIT_BASE_MISMATCH');
      return git_base;
    },
    async sourceBatch(refs) {
      const pin = config.semantic;
      requireValue(pin?.source_batch === true, 'SOURCE_BATCH_UNAVAILABLE');
      requireValue(Array.isArray(refs) && refs.length > 0 && refs.length <= 32, 'INVALID_SOURCE_BATCH');
      refs = refs.map(ref => sourceRef(ref, config.project_id));
      const selected = refs[0].snapshot;
      const seen = new Set();
      for (const ref of refs) {
        const key = JSON.stringify([ref.layer_id,ref.relative_path]);
        requireValue(ref.snapshot.snapshot_id === selected.snapshot_id && !seen.has(key), 'SOURCE_REF_MISMATCH');
        seen.add(key);
      }
      const json = JSON.stringify(refs);
      // Leave room for the interpreter, registry and quoting on Windows.
      requireValue(json.length <= 24576 && Buffer.byteLength(json) <= 65536, 'INVALID_SOURCE_BATCH');
      const {source_batch:page} = await call('source-batch', ['--snapshot',selected.snapshot_id,
        '--semantic-module',pin.module,'--semantic-sha256',pin.sha256,'--refs='+json]);
      const scope = createHash('sha256').update('semantic-v1\0'+config.registry+'\0'+config.project_id).digest('hex');
      requireValue(page?.scope === scope && page.snapshot === selected.snapshot_id, 'SOURCE_REF_MISMATCH');
      requireValue(Array.isArray(page.sources) && page.sources.length === refs.length &&
        Number.isSafeInteger(page.total_bytes) && page.total_bytes >= 0 && page.total_bytes <= MAX_BYTES);
      const texts = page.sources.map((row,i) => sourceText(row, refs[i]));
      requireValue(page.sources.reduce((n,row) => n+row.size_bytes,0) === page.total_bytes);
      return Object.freeze(texts);
    },
    async moduleIdentity(ref,onInput,{verifyInputs=false}={}) {
      const pin = config.semantic;
      requireValue(pin?.module_identity === true, 'SEMANTIC_MODULE_UNAVAILABLE');
      ref = sourceRef(ref,config.project_id);
      const path = ref.layer_id+'/'+ref.relative_path;
      const snapshot = ref.snapshot.snapshot_id;
      const {semantic:page} = await call('semantic-query', ['--snapshot',snapshot,
        '--semantic-module',pin.module,'--semantic-sha256',pin.sha256,'--semantic-cache',pin.cache,
        '--query',verifyInputs?'inputs':'identity','--path',path]);
      return moduleBinding(config,page,ref,onInput,verifyInputs);
    },
    async moduleSource(original, selected, {verifyInputs=false}={}) {
      const pin = config.semantic;
      requireValue(pin?.module_source === true, 'SEMANTIC_MODULE_UNAVAILABLE');
      original = sourceRef(original,config.project_id);
      const target = selected === undefined ? original.snapshot : snapshot(selected,config.project_id);
      const {layer_id,relative_path} = original;
      requireValue(!layer_id.includes('/'), 'SOURCE_REF_MISMATCH');
      const {module_source:page} = await call('module-source',['--snapshot',target.snapshot_id,
        '--semantic-module',pin.module,'--semantic-sha256',pin.sha256,'--semantic-cache',pin.cache,
        '--path',layer_id+'/'+relative_path,...(verifyInputs?['--verify-inputs']:[])]);
      // Only the new snapshot may supply a new digest. The original is
      // independently pinned by the saved receipt or the editor's binding.
      const ref = target.snapshot_id === original.snapshot.snapshot_id ? original :
        sourceRef({snapshot:target,layer_id,relative_path,raw_sha256:page?.source?.raw_sha256},config.project_id);
      const identity = moduleBinding(config,page,ref,undefined,verifyInputs);
      const input=page.module_input_id;
      return Object.freeze({ref,identity,text:sourceText(page.source,ref),
        ...(verifyInputs?{verification:page.verification}:{}),
        ...(page.source_set===undefined?{}:{source_set:page.source_set}),
        ...(input===undefined?{}:{snapshot_input_id:input})});
    },
    async semantic(selected, query, {name, path, offset = 0} = {}) {
      const pin = config.semantic;
      requireValue(pin, 'SEMANTIC_MODULE_UNAVAILABLE');
      selected = snapshot(selected, config.project_id);
      const literal = query === 'text';
      if (literal) requireValue(pin.text_search === true && path === undefined && typeof name === 'string' &&
        name.trim() && Buffer.byteLength(name) <= 256, 'INVALID_SEARCH');
      requireValue(['summary','definitions','references','module','dynamic','handlers','unlinked','text'].includes(query) &&
        (query !== 'unlinked' || (name === undefined && path === undefined)) &&
        Number.isSafeInteger(offset) && offset >= 0 && offset <= 3000000, 'INVALID_SEARCH');
      const args = ['--snapshot',selected.snapshot_id,'--semantic-module',pin.module,
        '--semantic-sha256',pin.sha256,'--semantic-cache',pin.cache,'--query',query,'--offset',String(offset)];
      for (const [key, value] of [['name',name],['path',path]]) {
        if (value === undefined) continue;
        requireValue(typeof value === 'string' && value.length > 0 && !controls.test(value) &&
          Buffer.byteLength(value) <= (key === 'name' ? 1024 : 4353), 'INVALID_SEARCH');
        args.push('--'+key+'='+value);
      }
      const {semantic} = await call('semantic-query', args);
      const scope = createHash('sha256').update('semantic-v1\0'+config.registry+'\0'+config.project_id).digest('hex');
      requireValue(semantic?.scope === scope && semantic.snapshot === selected.snapshot_id &&
        semantic.profile === (literal ? 'module-literal-v1' : 'bsl-lexical-forms-v1'), 'SOURCE_REF_MISMATCH');
      const count = n => Number.isSafeInteger(n) && n >= 0;
      requireValue(count(semantic.scanned) && count(semantic.reused) && Array.isArray(semantic.rows) &&
        semantic.rows.length <= 200 && (semantic.next_offset === null ||
          (semantic.rows.length > 0 && semantic.next_offset === offset + semantic.rows.length)));
      if (literal) {
        requireValue(semantic.query_sha256 === createHash('sha256').update(name).digest('hex'), 'SOURCE_REF_MISMATCH');
        const end = offset + semantic.rows.length;
        requireValue([semantic.modules,semantic.read_modules,semantic.read_bytes,semantic.total_matches].every(count) &&
          semantic.scanned + semantic.reused === semantic.modules &&
          semantic.scanned <= semantic.read_modules && semantic.read_modules <= semantic.modules &&
          semantic.total_matches <= 3000000 && (semantic.next_offset === null ?
            end === semantic.total_matches : end < semantic.total_matches));
        for (const row of semantic.rows) {
          requireValue(row?.kind === 'text' && typeof row.path === 'string' && !controls.test(row.path) &&
            /\.(bsl|os|bsp)$/iu.test(row.path) && typeof row.sha256 === 'string' && hash.test(row.sha256) &&
            count(row.line) && row.line > 0 && count(row.column) && row.column > 0 &&
            row.length === [...name].length && ['binding','candidate','dispatch','name'].every(k => !Object.hasOwn(row,k)));
        }
        return freeze(semantic);
      }
      for (const key of ['modules','definitions','sites','resolved','dynamic','forms','handlers','linked','unsupported','truncated_forms']) {
        requireValue(count(semantic.counts?.[key]));
      }
      if (query === 'unlinked') {
        const {modules,forms,handlers,linked} = semantic.counts;
        const end = offset + semantic.rows.length;
        requireValue(semantic.scanned + semantic.reused === modules + forms &&
          (semantic.next_offset === null ? end === handlers-linked : end < handlers-linked));
      }
      for (const row of semantic.rows) {
        requireValue(['definition','site','hypothesis','handler'].includes(row?.kind) &&
          typeof row.path === 'string' && !controls.test(row.path) && hash.test(row.sha256) &&
          (row.name === null || typeof row.name === 'string') &&
          (row.line === null || (count(row.line) && row.line > 0)) &&
          (row.column === undefined || (count(row.column) && row.column > 0)));
        if (query === 'unlinked') checkUnlinked(row,selected);
      }
      return query === 'unlinked' ? freeze(semantic) : semantic;
    },
    async navigationCapability() {
      const value = await capabilities();
      requireValue(value?.contract_version === 1 && value.platform === 'win32' &&
        value.scope === 'os-adapter-support', 'INVALID_CAPABILITIES_RESPONSE');
      const retained = value.capabilities?.['snapshot.retained.read'];
      requireValue(retained && typeof retained.supported === 'boolean' &&
        Array.isArray(retained.operations) && retained.operations.length <= 200 &&
        retained.operations.every(item => typeof item === 'string' && /^[a-z][a-z0-9-]{0,80}$/.test(item)),
        'INVALID_CAPABILITIES_RESPONSE');
      return Object.freeze({supported:retained.supported &&
        ['metadata-summary','metadata-search','metadata-object'].every(name => retained.operations.includes(name))});
    },
    async head() {
      const value = await call('project-head');
      requireValue(value?.project_id === config.project_id, 'PROJECT_MISMATCH');
      if (value.snapshot !== null) snapshot(value.snapshot, config.project_id);
      return value;
    },
    async sources(selected, { query = '', cursor = null } = {}) {
      selected = snapshot(selected, config.project_id);
      requireValue(typeof query === 'string' && [...query].length <= 256 && Buffer.byteLength(query) <= 1024 && !controls.test(query), 'INVALID_SEARCH');
      const args = ['--snapshot', selected.snapshot_id, '--kind', 'module', '--limit', '100'];
      if (query) args.push('--query='+query);
      if (cursor !== null) { requireValue(typeof cursor === 'string' && cursor.length <= 16384); args.push('--cursor', cursor); }
      const value = await call('source-list', args);
      requireValue(Array.isArray(value?.entries) && value.entries.length <= 100 &&
        (value.next_cursor === null || typeof value.next_cursor === 'string'));
      for (const entry of value.entries) {
        const ref = sourceRef(entry.ref, config.project_id);
        requireValue(JSON.stringify(ref.snapshot) === JSON.stringify(selected), 'SOURCE_REF_MISMATCH');
      }
      return value;
    },
    async source(ref, onVerified) {
      ref = sourceRef(ref, config.project_id);
      const value = await call('source-read', ['--snapshot', ref.snapshot.snapshot_id, '--layer='+ref.layer_id, '--path='+ref.relative_path, '--base64']);
      return sourceText(value, ref, onVerified);
    },
    async sourceAtSnapshot(original, selected) {
      const {layer_id, relative_path} = sourceRef(original, config.project_id);
      const pin = snapshot(selected, config.project_id);
      const value = await call('source-read', ['--snapshot',pin.snapshot_id,'--layer='+layer_id,
        '--path='+relative_path,'--base64']);
      const ref = sourceRef({snapshot:pin,layer_id,relative_path,raw_sha256:value?.raw_sha256},config.project_id);
      return Object.freeze({ref,text:sourceText(value,ref)});
    },
    async metadataSummary(selected, {layer = null} = {}) {
      selected = snapshot(selected, config.project_id);
      requireValue(layer === null || typeof layer === 'string' && /^[a-z][a-z0-9_-]{0,63}$/.test(layer), 'INVALID_SEARCH');
      const args = ['--snapshot', selected.snapshot_id];
      if (layer !== null) args.push('--layer='+layer);
      return metadataEnvelope(await call('metadata-summary', args), selected, {layer});
    },
    async metadataSearch(selected, {query = '', type = null, layer = null, offset = 0} = {}) {
      selected = snapshot(selected, config.project_id);
      for (const value of [query, ...(type === null ? [] : [type])]) requireValue(
        typeof value === 'string' && [...value].length <= 256 && Buffer.byteLength(value) <= 1024 && !controls.test(value), 'INVALID_SEARCH');
      requireValue(layer === null || typeof layer === 'string' && /^[a-z][a-z0-9_-]{0,63}$/.test(layer), 'INVALID_SEARCH');
      requireValue(Number.isSafeInteger(offset) && offset >= 0 && offset <= 20000, 'INVALID_SEARCH');
      const pin = config.semantic;
      if (pin?.metadata_search === true) {
        const args = ['--snapshot',selected.snapshot_id,'--semantic-module',pin.module,
          '--semantic-sha256',pin.sha256,'--semantic-cache',pin.cache,'--query','metadata','--offset',String(offset)];
        if (query) args.push('--name='+query);
        if (type !== null) args.push('--type='+type);
        if (layer !== null) args.push('--layer='+layer);
        const {semantic} = await call('semantic-query',args);
        return indexedMetadata(semantic,config,selected,offset,layer,type);
      }
      requireValue(offset === 0, 'INVALID_SEARCH');
      const args = ['--snapshot', selected.snapshot_id, '--query='+query, '--limit', '100'];
      if (type !== null) args.push('--type='+type);
      if (layer !== null) args.push('--layer='+layer);
      const value = metadataEnvelope(await call('metadata-search', args), selected, {layer});
      requireValue(Array.isArray(value.objects), 'INVALID_METADATA_RESPONSE');
      return value;
    },
    async metadataObject(selected, ref) {
      selected = snapshot(selected, config.project_id); ref = sourceRef(ref, config.project_id);
      requireValue(JSON.stringify(ref.snapshot) === JSON.stringify(selected), 'SOURCE_REF_MISMATCH');
      return metadataEnvelope(await call('metadata-object', ['--snapshot', selected.snapshot_id,
        '--layer='+ref.layer_id, '--path='+ref.relative_path]), selected, {objectRef:ref, layer:ref.layer_id});
    },
    async drafts({ status = 'active', after = null } = {}) {
      requireValue(['active', 'archived'].includes(status));
      const args = ['--status', status, '--limit', '25'];
      if (after !== null) { requireValue(uuid.test(after)); args.push('--after-draft-id', after); }
      const value = await call('draft-list', args);
      requireValue(Array.isArray(value?.items) && value.items.length <= 25 && (value.next_after === null || uuid.test(value.next_after)));
      value.items.forEach(item => { receipt(item, config.project_id); requireValue(item.status === status); });
      return value;
    },
    async history(id, { before = null } = {}) {
      requireValue(uuid.test(id));
      const args = ['--draft-id', id, '--limit', '25'];
      if (before !== null) { requireValue(Number.isSafeInteger(before) && before > 0); args.push('--before-revision', String(before)); }
      const value = await call('draft-history', args);
      requireValue(Array.isArray(value?.items) && value.items.length <= 25 &&
        (value.next_before === null || Number.isSafeInteger(value.next_before) && value.next_before > 0));
      let previous = before ?? Infinity;
      value.items.forEach(item => {
        receipt(item, config.project_id);
        requireValue(item.draft_id === id && item.revision < previous);
        previous = item.revision;
      });
      return value;
    },
    async draft(id, revision) {
      requireValue(uuid.test(id) && Number.isSafeInteger(revision) && revision > 0);
      const value = await call('draft-get', ['--draft-id', id, '--revision', String(revision)]);
      return { receipt: value.receipt, text: draftText(value, config.project_id, id, revision) };
    },
    async proposal(id, revision) {
      requireValue(uuid.test(id) && Number.isSafeInteger(revision) && revision > 0);
      const value = await call('draft-get', ['--draft-id', id, '--revision', String(revision)]);
      draftText(value, config.project_id, id, revision);
      return value;
    },
    async createProposal(ref, refFile, replacementFile) {
      ref=sourceRef(ref,config.project_id);
      for(const value of [refFile,replacementFile]) requireValue(typeof value==='string'&&/^[A-Za-z]:\\/.test(value)&&!controls.test(value),'INVALID_EDIT_PATH');
      const value=(await call('proposal-create',['--snapshot',ref.snapshot.snapshot_id,'--source-ref-json',refFile,'--replacement-file',replacementFile])).proposal;
      sameRef(value?.source_ref,ref,config.project_id);requireValue(hash.test(value.content_id)&&value.original?.raw_sha256===ref.raw_sha256);
      decode(value.replacement?.base64,value.replacement?.size_bytes,value.replacement?.raw_sha256);
      return value;
    },
    async saveDraft(base, proposalFile, contentId, operation) {
      receipt(base,config.project_id);requireValue(uuid.test(operation)&&hash.test(contentId));
      requireValue(typeof proposalFile==='string'&&/^[A-Za-z]:\\/.test(proposalFile)&&!controls.test(proposalFile),'INVALID_EDIT_PATH');
      const value=await call('draft-save',['--draft-id',base.draft_id,'--operation-id',operation,'--expected-revision',String(base.revision),
        '--snapshot',base.source_ref.snapshot.snapshot_id,'--proposal-json',proposalFile,'--title='+base.title]);
      receipt(value,config.project_id);sameRef(value.source_ref,base.source_ref,config.project_id);
      requireValue(value.draft_id===base.draft_id&&value.revision===base.revision+1&&value.operation_id===operation&&value.proposal_content_id===contentId,'DRAFT_REVISION_MISMATCH');
      return value;
    },
    async createDraft(ref, id, title, proposalFile, contentId, operation) {
      ref=sourceRef(ref,config.project_id);draftTitle(title);
      requireValue(uuid.test(id)&&uuid.test(operation)&&hash.test(contentId));
      requireValue(typeof proposalFile==='string'&&/^[A-Za-z]:\\/.test(proposalFile)&&!controls.test(proposalFile),'INVALID_EDIT_PATH');
      const value=await call('draft-save',['--draft-id',id,'--operation-id',operation,'--expected-revision','0',
        '--snapshot',ref.snapshot.snapshot_id,'--proposal-json',proposalFile,'--title='+title]);
      receipt(value,config.project_id);sameRef(value.source_ref,ref,config.project_id);
      requireValue(value.draft_id===id&&value.revision===1&&value.operation_id===operation&&value.proposal_content_id===contentId&&
        value.title===title&&value.outcome==='committed'&&value.action==='draft.saved'&&value.status==='active','DRAFT_REVISION_MISMATCH');
      return value;
    },
    async bslCheck({receipt: saved, proposal, file}) {
      receipt(saved,config.project_id);
      requireValue(NATIVE_CORE_VERSIONS.includes(config.core_version),'BSL_REQUIRES_DEV8');
      requireValue(typeof file==='string'&&/^[A-Za-z]:\\/.test(file)&&!controls.test(file),'INVALID_BSL_PATH');
      const value=await call('proposal-check',['--snapshot',saved.source_ref.snapshot.snapshot_id,
        '--proposal-json',file,'--diagnostics-profile',PROFILE]);
      validateBsl(value,saved,proposal);return value;
    },
    async testProfiles() {
      requireValue(NATIVE_CORE_VERSIONS.includes(config.core_version),'TEST_REQUIRES_DEV8');
      return validateProfiles(await call('test-profile-list'));
    },
    async testCheck({id, receipt:saved, proposal, file, profile}) {
      requireValue(NATIVE_CORE_VERSIONS.includes(config.core_version),'TEST_REQUIRES_DEV8');
      receipt(saved,config.project_id);requireValue(uuid.test(id),'INVALID_OPERATION_ID');validateProfiles([profile]);
      requireValue(profile.enabled,'TEST_PROFILE_UNAVAILABLE');
      requireValue(typeof file==='string'&&/^[A-Za-z]:\\/.test(file)&&!controls.test(file),'INVALID_TEST_PATH');
      return validateTests(await call('proposal-test',['--snapshot',saved.source_ref.snapshot.snapshot_id,'--proposal-json',file,'--test-profile',profile.profile_id,'--operation-id',id]),id,saved,proposal,profile);
    },
    async testQualifyCapability() {
      const value = await capabilities();
      requireValue(value?.contract_version === 1 && typeof value.platform === 'string' &&
        value.scope === 'os-adapter-support', 'INVALID_CAPABILITIES_RESPONSE');
      const group = value.capabilities?.['native.evidence.read'];
      // Advertised operation admits the read-only action; the Core version number does not.
      return Object.freeze({supported: group?.supported === true && Array.isArray(group.operations) &&
        group.operations.length <= 200 && group.operations.includes('test-run-qualify')});
    },
    async testQualify(id) {
      requireValue(uuid.test(id), 'INVALID_OPERATION_ID');
      return validateQualification(await call('test-run-qualify', ['--operation-id', id]), id, config.project_id);
    },
    async testResult(id) {
      requireValue(NATIVE_CORE_VERSIONS.includes(config.core_version),'TEST_REQUIRES_DEV8');requireValue(uuid.test(id),'INVALID_OPERATION_ID');
      const value=await call('proposal-test-result',['--operation-id',id]);
      requireValue(value?.run_id===id&&['completed','failed','incomplete'].includes(value.status),'TEST_RESULT_MISMATCH');
      return value;
    },
    async platformCheck({id, ref, contentId, proposal, platform, platformHash, savedDraft}) {
      requireValue(NATIVE_CORE_VERSIONS.includes(config.core_version), 'PLATFORM_REQUIRES_DEV8');
      requireValue(uuid.test(id) && hash.test(platformHash) && hash.test(contentId));
      ref = sourceRef(ref, config.project_id);
      for (const value of [proposal, platform]) requireValue(typeof value === 'string' &&
        /^[A-Za-z]:\\/.test(value) && !controls.test(value), 'INVALID_PLATFORM_PATH');
      const pin=config.semantic, selection=[];
      if (pin?.compile_save) {
        requireCompileTicket(savedDraft);
        selection.push('--bind-draft-id',savedDraft.draft_id,'--revision',String(savedDraft.revision),
          '--save-operation-id',savedDraft.operation_id,'--semantic-module',pin.module,'--semantic-sha256',pin.sha256);
      } else requireValue(savedDraft===undefined,'PLATFORM_REQUEST_INVALID');
      const value = await call('proposal-platform-check', ['--snapshot', ref.snapshot.snapshot_id,
        '--proposal-json', proposal, '--platform', platform, '--platform-sha256', platformHash, '--operation-id', id,
        ...selection]);
      requireValue(value?.run_id === id && value.proposal_content_id === contentId &&
        isDeepStrictEqual(value.saved_draft,savedDraft) &&
        value.platform_executable_sha256 === platformHash, 'PLATFORM_RESULT_MISMATCH');
      sameRef(value.source_ref, ref, config.project_id);
      return value;
    },
    async compileInputs({id,receipt,platformHash,bind_save,savedDraft}) {
      const pin = config.semantic;
      requireValue(NATIVE_CORE_VERSIONS.includes(config.core_version), 'PLATFORM_REQUIRES_DEV8');
      requireValue(pin?.module_identity === true, 'SEMANTIC_MODULE_UNAVAILABLE');
      const ref = sourceRef(receipt?.source_ref,config.project_id);
      requireValue(uuid.test(id) && hash.test(platformHash) && receipt.project_id===config.project_id &&
        uuid.test(receipt.draft_id) && uuid.test(receipt.operation_id) && hash.test(receipt.proposal_content_id) &&
        Number.isSafeInteger(receipt.revision) && receipt.revision>0,'PLATFORM_REQUEST_INVALID');
      // The recorded intent chooses the historical format independently of today's launch profile.
      if (bind_save===true) {
        requireCompileTicket(savedDraft);
        requireValue(savedDraft.draft_id===receipt.draft_id && savedDraft.operation_id===receipt.operation_id &&
          savedDraft.revision===receipt.revision,'PLATFORM_REQUEST_INVALID');
      } else requireValue(bind_save===undefined && savedDraft===undefined,'PLATFORM_REQUEST_INVALID');
      const {compile_inputs:r} = await call('proposal-platform-result', [
        '--operation-id',id,'--verify-draft-id',receipt.draft_id,'--revision',String(receipt.revision),
        '--platform-sha256',platformHash,'--semantic-module',pin.module,'--semantic-sha256',pin.sha256,
        ...(bind_save ? ['--save-operation-id',receipt.operation_id] : [])]);
      requireValue(r?.schema===1 && r.scope==='retained-compile-inputs-v1' &&
        r.project_id===config.project_id && r.snapshot_id===ref.snapshot.snapshot_id && r.run_id===id &&
        r.draft_id===receipt.draft_id && r.operation_id===receipt.operation_id && r.revision===receipt.revision &&
        r.platform_executable_sha256===platformHash && r.proposal_content_id===receipt.proposal_content_id &&
        [r.report_sha256,r.baseline_input_sha256,r.candidate_input_sha256,r.candidate_sha256,
         r.module_input_id,r.source_set_id,r.build_inputs_id].every(x=>typeof x==='string' && hash.test(x)) &&
        [r.files,r.baseline_bytes,r.candidate_bytes].every(x=>Number.isSafeInteger(x) && x>0) &&
        [r.baseline,r.candidate].every(x=>['passed','diagnostics_present'].includes(x)) &&
        r.status===(r.baseline==='passed' && r.candidate==='passed'?'passed':'diagnostics') &&
        (bind_save ? r.draft_binding==='saved_operation' && r.binding_id===savedDraft.binding_id :
          r.draft_binding==='proposal_content_only' && r.binding_id===undefined) && r.evidence==='local_unattested' &&
        r.runtime_dependencies==='not_fully_pinned' && r.tests==='not_run' &&
        r.build==='unobserved' && r.database==='unobserved' && r.live_verified===false && r.write_allowed===false,
        'PLATFORM_RESULT_MISMATCH');
      return r;
    },
    async platformResult(id) {
      requireValue(NATIVE_CORE_VERSIONS.includes(config.core_version), 'PLATFORM_REQUIRES_DEV8');
      requireValue(uuid.test(id), 'INVALID_OPERATION_ID');
      const value = await call('proposal-platform-result', ['--operation-id', id]);
      requireValue(value?.run_id === id && ['completed', 'failed', 'incomplete'].includes(value.status), 'PLATFORM_RESULT_MISMATCH');
      if (value.request !== null) requireValue(value.request?.run_id === id && value.request.project_id === config.project_id, 'PLATFORM_RESULT_MISMATCH');
      if (value.status === 'completed') {
        requireValue(value.report?.run_id === id && hash.test(value.report.report_sha256), 'PLATFORM_RESULT_MISMATCH');
        sourceRef(value.report.source_ref, config.project_id);
      }
      if (value.status === 'failed') requireValue(value.failure?.run_id === id && value.failure.project_id === config.project_id, 'PLATFORM_RESULT_MISMATCH');
      return value;
    },
    async receipt(operation) {
      requireValue(uuid.test(operation), 'INVALID_OPERATION_ID');
      const value = await call('draft-receipt', ['--operation-id', operation]);
      if (value !== null) {
        receipt(value, config.project_id);
        requireValue(value.operation_id === operation, 'OPERATION_MISMATCH');
      }
      return value;
    },
  });
}
function gitCommits(value,allowDraft=false) {
  const valid = s => typeof s === 'string' && /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(s);
  const {base_commit,tip_commit,draft_commit} = value ?? {};
  const three=allowDraft && Object.hasOwn(value ?? {},'draft_commit');
  const fields=three?'base_commit,draft_commit,tip_commit':'base_commit,tip_commit';
  requireValue(valid(base_commit) && valid(tip_commit) && base_commit !== tip_commit &&
    base_commit.length === tip_commit.length && Object.keys(value).sort().join(',') === fields &&
    (!three || (valid(draft_commit) && draft_commit.length===base_commit.length &&
      draft_commit!==base_commit && draft_commit!==tip_commit)),
    'GIT_BASE_INVALID');
  return Object.freeze(three ? {base_commit,tip_commit,draft_commit} : {base_commit,tip_commit});
}
function gitModuleSelection(module) {
  const {path,plan_id}=module??{};
  const follow=module?.follow_moves===true, descriptor=module?.descriptor===true;
  const keys=['path','plan_id'];
  if (descriptor) keys.push('descriptor');
  else if (follow) {
    keys.push('follow_moves');
    for (const key of ['current_layer','upstream_layer']) {
      if (!Object.hasOwn(module,key)) continue;
      requireValue(typeof module[key]==='string' && /^[a-z][a-z0-9_-]{0,63}$/.test(module[key]),'GIT_PLAN_SELECTION_MISMATCH');
      keys.push(key);
    }
  }
  requireValue(!Array.isArray(module) && Object.keys(module??{}).sort().join(',')===keys.sort().join(',') &&
    typeof path==='string' && (descriptor?/\.(xml|mdo)$/.test(path):path.endsWith('.bsl')) &&
    Buffer.byteLength(path)<=4096 && !controls.test(path) && !path.includes('\\') &&
    path.split('/').every(s=>s && s!=='.' && s!=='..') &&
    typeof plan_id==='string' && hash.test(plan_id),'GIT_PLAN_SELECTION_MISMATCH');
  return Object.freeze(Object.fromEntries(keys.map(k=>[k,module[k]])));
}

function gitFilePins(value) {
  const {base_commit,current_commit,tip_commit,base_snapshot}=value??{};
  requireValue(Object.keys(value??{}).sort().join(',')==='base_commit,base_snapshot,current_commit,tip_commit' &&
    typeof base_snapshot==='string' && hash.test(base_snapshot),'GIT_BASE_INVALID');
  gitCommits({base_commit,tip_commit});
  requireValue(typeof current_commit==='string' && current_commit.length===base_commit.length &&
    /^[0-9a-f]+$/.test(current_commit) && current_commit!==base_commit && current_commit!==tip_commit,'GIT_BASE_INVALID');
  return Object.freeze({base_commit,current_commit,tip_commit,base_snapshot});
}
module.exports = { createClient, takeSource, sourceText, draftText, sourceRef, draftTitle, profileConfig, gitCommits, gitFilePins, gitModuleSelection, MAX_OUTPUT };
