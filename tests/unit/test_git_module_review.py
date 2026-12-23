"""Review one module of a pinned Git page against real retained Designer/EDT descriptors."""
import json
import os
from pathlib import Path
import shutil
import subprocess

import pytest

from test_posix_snapshot_session import MODULE, make_generation
from test_retained_git_plan import arguments, denied, read, stable_hash, triple
from test_semantic_core import BOUND_FORM, FORM_MODULE, FORM_MDO, FORM_ID, OWNER_ID, native, private_launcher

LOCAL = b"Procedure LocalEdit() Export\r\nEndProcedure\r\n"
INCOMING = b"Procedure Incoming() Export\r\nEndProcedure\r\n"
EXTRA_ID = "8e68eb13-aabd-4165-b93a-c684a1b46c8c"


def form_history(tmp_path, monkeypatch, make_generation, *, edt=False, altered=None, absent=False):
    name = FORM_MODULE.replace("Ext/Form/", "") if edt else FORM_MODULE
    files = {"Documents/Order/Order.mdo": FORM_MDO, name: b"Procedure Open()\nEndProcedure\n"} if edt else BOUND_FORM[1]
    local = {**files, name: LOCAL}
    if absent:
        del local[name]
    if altered:
        for k, raw in local.items():
            local[k] = raw.replace(altered.encode(), EXTRA_ID.encode()).replace(altered.upper().encode(), EXTRA_ID.encode())
    pair = triple(tmp_path, monkeypatch, make_generation, source_format="edt" if edt else "designer_xml",
                  extra=files, local=local, incoming={name: INCOMING})
    return pair, name


def inspect(pair, report, path, **extra):
    changes = dict(pair.params, **pair.selected, plan_module=path, expect_plan_id=report["plan"]["plan_id"])
    result = pair.runtime.snapshot_git_base(pair.ctx, **(changes | extra))
    assert result["git_base"] == report
    return result["module_review"]


@native
@pytest.mark.parametrize("edt", [False, True])
def test_git_module_review_binds_the_real_owner_once_per_snapshot(tmp_path, monkeypatch, make_generation, edt):
    from rentgen_core import _posix_snapshot_session as posix
    pair, path = form_history(tmp_path, monkeypatch, make_generation, edt=edt)
    report = read(pair)
    counts = {}
    original = posix._PosixSnapshotSession.read_source

    def trace(self, ref):
        key = ref.snapshot.snapshot_id, ref.relative_path
        counts[key] = counts.get(key, 0) + 1
        return original(self, ref)

    monkeypatch.setattr(posix._PosixSnapshotSession, "read_source", trace)
    proof = inspect(pair, report, path)
    assert counts == {(s.snapshot.snapshot_id, p): 1 for s in [pair.first, pair.current, pair.second] for p in s.contents}
    assert proof["schema"] == 1 and proof["scope"] == "git-module-review-v1"
    assert proof["path"] == path and proof["action"] == "conflict"
    assert proof["plan_id"] == report["plan"]["plan_id"] and proof["evidence_id"] == report["evidence_id"]
    assert proof["state"] == "same_identity"
    assert proof["vendor_verified"] is proof["live_verified"] is proof["write_allowed"] is False
    assert proof["review_id"] == stable_hash({k: v for k, v in proof.items() if k != "review_id"})
    item = next(r for r in report["plan"]["items"] if r["path"] == path)
    for role in ["base", "current", "upstream"]:
        side = proof[role]
        assert side["layer_root"] == "." and side["layer_kind"] == "base"
        identity = side["identity"]
        assert identity["snapshot"] == report[role]["snapshot"]["snapshot_id"]
        assert identity["path"] == "base/" + path and identity["sha256"] == item[role]["sha256"]
        assert identity["source_format"] == ("edt" if edt else "designer_xml")
        assert identity["owner"]["uuid"] == OWNER_ID and identity["object"]["uuid"] == FORM_ID
        assert (identity["object"]["kind"], identity["owner"]["kind"]) == ("Form", "Document")
        assert stable_hash(dict(schema=1, kind="rentgen.snapshot-module", identity=identity)) == side["module_input_id"]


@native
@pytest.mark.parametrize("altered,absent,state", [(OWNER_ID, False, "owner_changed"),
    (FORM_ID, False, "object_changed"), (None, True, "presence_changed")])
def test_file_name_alone_is_not_identity(tmp_path, monkeypatch, make_generation, altered, absent, state):
    pair, path = form_history(tmp_path, monkeypatch, make_generation, altered=altered, absent=absent)
    report = read(pair)
    proof = inspect(pair, report, path)
    assert proof["state"] == state
    assert (proof["current"] is None) is absent
    assert proof["write_allowed"] is False


@native
def test_module_selection_needs_an_exact_page_and_compatible_capture(tmp_path, monkeypatch, make_generation):
    pair, path = form_history(tmp_path, monkeypatch, make_generation)
    report = read(pair)
    pin = report["plan"]["plan_id"]
    denied("GIT_BASE_INVALID", pair, **pair.selected, plan_module=path)
    denied("GIT_BASE_INVALID", pair, **pair.selected, expect_plan_id=pin)
    denied("GIT_BASE_INVALID", pair, plan_module=path, expect_plan_id=pin)
    for name in ["", "../" + path, path.replace("/", "\\"), "Documents/Order.xml"]:
        denied("GIT_BASE_INVALID", pair, **pair.selected, plan_module=name, expect_plan_id=pin)
    denied("GIT_PLAN_SELECTION_MISMATCH", pair, **pair.selected, plan_module=path, expect_plan_id="a"*64)
    denied("GIT_PLAN_SELECTION_MISMATCH", pair, **pair.selected,
           plan_module="CommonModules/Unlisted/Ext/Module.bsl", expect_plan_id=pin)
    denied("GIT_MODULE_IDENTITY_UNAVAILABLE", pair, **pair.selected, plan_module=MODULE, expect_plan_id=pin)
    assert read(pair) == report


@native
@pytest.mark.skipif(not os.environ.get("RENTGEN_TEST_WORKBENCH_WASM"), reason="Requires the built editor runtime")
def test_only_the_selected_bsl_on_the_selected_page_reaches_the_editor(tmp_path, monkeypatch, make_generation):
    from dataclasses import asdict
    from test_retained_git_base import sha
    files = {**BOUND_FORM[1], **{f"Before/{i:03}.bin": b"x" for i in range(135)}}
    pair = triple(tmp_path, monkeypatch, make_generation, source_format="designer_xml",
                  extra=files, local={**BOUND_FORM[1], FORM_MODULE: LOCAL}, incoming={FORM_MODULE: INCOMING})
    first = read(pair)["plan"]
    cursor = first["next_cursor"]
    assert cursor and FORM_MODULE not in {r["path"] for r in first["items"]}
    args = dict(**pair.selected, plan_module=FORM_MODULE, expect_plan_id=first["plan_id"])
    denied("GIT_PLAN_SELECTION_MISMATCH", pair, **args)
    report = read(pair, plan_cursor=cursor)
    command = arguments(pair, private_launcher(tmp_path), **args, plan_cursor=cursor)
    def run(*extra):
        return subprocess.run([*command, *extra], cwd=tmp_path, capture_output=True, timeout=60)
    called = run()
    assert called.returncode == 0, called.stdout[:250]
    payload = json.loads(called.stdout)["result"]
    assert set(payload) == {"git_base", "module_review"} and payload["git_base"] == report
    assert payload["module_review"]["state"] == "same_identity"
    for flag,value in [("--plan-module", FORM_MODULE), ("--expect-plan-id", first["plan_id"])]:
        duplicate = run(flag, value)
        assert duplicate.returncode != 0 and b'"module_review"' not in duplicate.stdout
    request = dict(selection=dict(project_id=pair.ctx.project_id,
        head=asdict(pair.runtime.head(pair.ctx.principal, pair.ctx.project_id)),
        **{k:pair.params[k] for k in ("base_snapshot", "snapshot", "git_sha256", "base_commit", "tip_commit")}),
        **pair.selected, cursor=cursor, module=dict(path=FORM_MODULE, plan_id=first["plan_id"]))
    wasm = Path(os.environ["RENTGEN_TEST_WORKBENCH_WASM"]).resolve(strict=True)
    shutil.copyfile(wasm,tmp_path / "workbench.wasm")
    bridge = """
const fs = require('node:fs');
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const {loadIndex} = require('./integrations/vscode-rentgen/lib/rust-index.cjs');
const [dir, hash] = process.argv.slice(1);
loadIndex(dir, hash).then(runtime=>{
  const {request,report} = JSON.parse(fs.readFileSync(0,'utf8'));
  const verify = (req,body)=>runtime.correlateGitFiles(req,body);
  const digest = value=>createHash('sha256').update(JSON.stringify(value)).digest('hex');
  const view = verify(request, report);
  assert.deepEqual(view.module_review,report.module_review);
  for(const change of [q=>delete q.module,q=>q.cursor=null,q=>q.module.plan_id='3'.repeat(64),
      q=>q.module.path='Other.bsl',q=>q.module.write=true]){
    const req=structuredClone(request); change(req);
    assert.throws(()=>verify(req,report), /GIT_BASE_MISMATCH/);
  }
  for(const change of [r=>r.state='owner_changed',r=>r.objects_match=false,r=>r.write_allowed=true,
      r=>r.extra=true,r=>r.base=null,r=>r.current=r.base,r=>r.current.layer_root='elsewhere',
      r=>r.current.module_input_id='2'.repeat(64),r=>r.upstream.identity.owner.uuid=r.upstream.identity.object.uuid,
      r=>r.current.identity.sha256='e'.repeat(64),r=>r.base.identity.snapshot=r.current.identity.snapshot]){
    const body=structuredClone(report),r=body.module_review;
    change(r);
    delete r.review_id;
    r.review_id=digest(r);
    assert.throws(()=>verify(request,body), /GIT_BASE_MISMATCH/);
  }
  process.stdout.write(JSON.stringify(view));
}).catch(e=>{ console.error(e.message); process.exitCode=1; });
"""
    result = subprocess.run(["node", "-e", bridge, tmp_path, sha(wasm.read_bytes())],
        cwd=Path(__file__).resolve().parents[2], timeout=45, check=True, capture_output=True,
        input=json.dumps(dict(request=request, report=payload),sort_keys=True).encode())
    view = json.loads(result.stdout)
    assert view["plan_id"] == first["plan_id"] and view["module_review"] == payload["module_review"]
    assert view["module_display"]["message"] == "Идентификаторы и описания совпадают"
    for name in [FORM_ID,OWNER_ID]:
        assert view["module_display"]["detail"].count(name)==3
    stale = list(command)
    stale[stale.index("--expect-plan-id")+1] = report["evidence_id"]
    refusal = subprocess.run(stale, cwd=tmp_path, capture_output=True, timeout=60)
    assert refusal.returncode and json.loads(refusal.stdout)["error"]["code"] == "GIT_PLAN_SELECTION_MISMATCH"


@native
@pytest.mark.parametrize("edt", [False, True])
def test_same_uuid_is_not_an_unchanged_descriptor(tmp_path, monkeypatch, make_generation, edt):
    module = FORM_MODULE.replace("Ext/Form/", "") if edt else FORM_MODULE
    files = {"Documents/Order/Order.mdo": FORM_MDO, module: b"Procedure Open()\nEndProcedure\n"} if edt else BOUND_FORM[1]
    local = {name: body + b"\n" for name, body in files.items()}
    pair = triple(tmp_path, monkeypatch, make_generation, "sha256", extra=files,
                  source_format="edt" if edt else "designer_xml", local=local, incoming={module: INCOMING})
    review = inspect(pair, read(pair), module)
    assert review["objects_match"] and review["owners_match"] and review["formats_match"]
    assert review["state"] == "same_identity" and review["descriptors_match"] is False


@native
@pytest.mark.parametrize("problem", ["unknown", "duplicate", "bad_xml", "wrong_name"])
def test_incomplete_module_identity_does_not_weaken_the_plain_file_plan(tmp_path, monkeypatch, make_generation, problem):
    files = BOUND_FORM[1]
    local = {**files, FORM_MODULE: LOCAL}
    if problem == "duplicate":
        local["Documents/Other.xml"] = files["Documents/Order.xml"].replace(b">Order<", b">Other<")
    if problem == "bad_xml":
        local["Documents/Order.xml"] = b"<broken>"
    if problem == "wrong_name":
        local["Documents/Order.xml"] = files["Documents/Order.xml"].replace(b">Order<", b">Order2<")
    pair = triple(tmp_path, monkeypatch, make_generation, extra=files, local=local,
                  source_format="unknown" if problem == "unknown" else "designer_xml",
                  incoming={FORM_MODULE: INCOMING})
    before = read(pair)
    denied("GIT_MODULE_IDENTITY_UNAVAILABLE", pair, **pair.selected,
           plan_module=FORM_MODULE, expect_plan_id=before["plan"]["plan_id"])
    assert read(pair) == before


@native
@pytest.mark.parametrize("layer", ["base", "addon"])
def test_review_a_common_module_and_a_form_from_the_editor_fixture(tmp_path, monkeypatch, make_generation, layer):
    from scripts.verification.editor_workbench import fixture
    folder = tmp_path / "owned"
    fixture.write_sources(folder)
    origin = folder / layer
    files = {p.relative_to(origin).as_posix(): p.read_bytes() for p in origin.rglob("*") if p.is_file()}
    edit = {k: raw+b"\n" for k, raw in files.items() if k.endswith(".bsl")}
    pair = triple(tmp_path, monkeypatch, make_generation, extra=files,
                  source_format="designer_xml", local={**files, **edit}, incoming=edit)
    report = read(pair)
    form = inspect(pair, report, fixture.MODULE)
    suffix = "1" if layer == "base" else "2"
    assert form["state"] == "same_identity" and form["action"] == "same_change"
    assert form["current"]["identity"]["object"]["uuid"] == "adc52bb8-354f-427a-9de7-0e6dc8114a0"+suffix
    assert form["current"]["identity"]["owner"]["uuid"] == "6d493a08-e8f2-4c4b-a94b-0e5ef9e6133"+suffix
    if layer == "base":
        common = inspect(pair, report, fixture.UPDATE_PATH)
        assert common["review_id"] != form["review_id"]
        identity = common["base"]["identity"]
        assert identity["object"]["uuid"] == "e907b315-5664-4ac4-b783-83cb92ddb542"
        assert identity["owner"] is None


@native
def test_access_revoked_during_last_module_recheck_returns_no_review(tmp_path, monkeypatch, make_generation):
    from project_access_test_support import revoke_membership
    from rentgen_core import _posix_snapshot_session as posix
    pair, path = form_history(tmp_path, monkeypatch, make_generation)
    report = read(pair)
    original = posix._PosixSnapshotSession.read_source
    revoked = []

    def revoke(self, ref):
        data = original(self, ref)
        if ref.snapshot == pair.current.snapshot and ref.relative_path == path:
            with pair.first.state.transaction(pair.first.owner, write=True) as tx:
                revoke_membership(tx, pair.first.principal)
            revoked.append(True)
        return data

    monkeypatch.setattr(posix._PosixSnapshotSession, "read_source", revoke)
    denied("PROJECT_FORBIDDEN", pair, **pair.selected, plan_module=path, expect_plan_id=report["plan"]["plan_id"])
    assert revoked == [True]


@native
def test_review_reconciles_catalog_layers_with_the_retained_manifest(tmp_path, monkeypatch, make_generation):
    from dataclasses import replace
    from rentgen_core.authorization import StateTransaction
    pair, path = form_history(tmp_path, monkeypatch, make_generation)
    initial = read(pair)
    # EDT can use XML descriptors as well. Same paths, bytes and UUIDs
    # must not turn a different catalog label into verified metadata.
    layers = StateTransaction.get_snapshot_layers

    def relabel(tx, pin):
        result = layers(tx, pin)
        return tuple(replace(row, source_format="edt") for row in result)
    monkeypatch.setattr(StateTransaction, "get_snapshot_layers", relabel)
    denied("GIT_TREE_MISMATCH",pair, **pair.selected, plan_module=path, expect_plan_id=initial["plan"]["plan_id"])
    assert read(pair) == initial
