"""Follow retained BSL identity across file-plan pages in a real local Git history."""
import os

import pytest

from test_git_module_review import (EXTRA_ID, INCOMING, LOCAL, inspect)
from test_posix_snapshot_session import make_generation
from test_retained_git_plan import denied, read, stable_hash, triple
from test_semantic_core import BOUND_FORM, FORM_ID, FORM_MDO, FORM_MODULE, OWNER_ID, native


def moved_name(path):
    return path.replace("Order", "Replacement").replace("Item", "Changed")


def history(tmp_path, monkeypatch, make_generation, *, edt=False, split=False, alter=None, padded=False):
    old = FORM_MODULE.replace("Ext/Form/", "") if edt else FORM_MODULE
    base = {"Documents/Order/Order.mdo": FORM_MDO, old: b"Procedure Open()\nEndProcedure\n"} if edt else BOUND_FORM[1]
    local = {moved_name(k): v.replace(b"Order", b"Replacement").replace(b"Item", b"Changed")
             for k, v in base.items()}
    local[moved_name(old)] = LOCAL
    if split:
        local.update({f"Documents/Padding/{n:03}.dat": b"padding" for n in range(132)})
    if padded:
        assert split
        shared = {f"Templates/T{n:04}.bin": b"x"*8192 for n in range(1024 - 3 - len(local))}
        base = {**base, **shared, **{f"Documents/Padding/{n:03}.dat": b"prior" for n in range(132)}}
        local.update(shared)
    if alter:
        alter(local)
    pair = triple(tmp_path, monkeypatch, make_generation, source_format="edt" if edt else "designer_xml",
                  extra=base, local=local, incoming={old: INCOMING})
    return pair, old


def follow(pair, report, name, **extra):
    params = dict(pair.params, **pair.selected, follow_plan_module=name, expect_plan_id=report["plan"]["plan_id"])
    out = pair.runtime.snapshot_git_base(pair.ctx, **(params | extra))
    assert out["git_base"] == report
    proof = out["module_review"]
    assert proof["schema"] == 2 and proof["scope"] == "git-module-review-v2"
    assert proof["review_id"] == stable_hash({k: v for k, v in proof.items() if k != "review_id"})
    assert proof["vendor_verified"] is proof["live_verified"] is proof["write_allowed"] is False
    return proof


@native
@pytest.mark.parametrize("edt", [False, True])
@pytest.mark.parametrize("split", [False, True])
def test_follow_the_owner_and_form_even_if_bsl_and_both_names_changed(tmp_path, monkeypatch, make_generation, edt, split):
    pair, old = history(tmp_path, monkeypatch, make_generation, edt=edt, split=split)
    report = read(pair)
    legacy = inspect(pair, report, old)
    assert legacy["state"] == "presence_changed" and legacy["current"] is None
    assert (report["plan"]["next_cursor"] is not None) == split
    proof = follow(pair, report, old)
    assert proof["state"] == "path_changed" and proof["descriptors_match"] is False
    assert proof["objects_match"] and proof["owners_match"] and proof["formats_match"] and proof["layers_match"]
    assert proof["action"] == legacy["action"] and proof["path"] == old
    assert proof["locations"] == {"base": old, "current": moved_name(old), "upstream": old}
    assert proof["base"] == legacy["base"] and proof["upstream"] == legacy["upstream"]
    identity = proof["current"]["identity"]
    assert identity["path"] == "base/" + moved_name(old)
    assert identity["owner"]["uuid"] == OWNER_ID and identity["owner"]["name"] == "Replacement"
    assert identity["object"]["uuid"] == FORM_ID and identity["object"]["name"] == "Changed"
    assert len(proof["move_pages"]) == int(split)
    if split:
        last = read(pair, plan_cursor=report["plan"]["next_cursor"])["plan"]
        assert proof["move_pages"] == [{"offset": 128, "items": last["items"]}]
    assert read(pair) == report


@native
@pytest.mark.parametrize("problem", ["different_object", "different_owner", "copy", "duplicate", "orphan", "broken"])
def test_no_identity_guess_even_with_the_same_module_bytes(tmp_path, monkeypatch, make_generation, problem):
    def alter(files):
        files[moved_name(FORM_MODULE)] = BOUND_FORM[1][FORM_MODULE]
        parent = "Documents/Replacement.xml"
        child = "Documents/Replacement/Forms/Changed.xml"
        if problem == "different_owner":
            files[parent] = files[parent].replace(OWNER_ID.encode(), EXTRA_ID.encode())
        if problem == "different_object":
            files[child] = files[child].replace(FORM_ID.upper().encode(), EXTRA_ID.encode())
        if problem == "copy":
            files.update(BOUND_FORM[1])
            files[FORM_MODULE] = LOCAL
        if problem == "duplicate":
            files["Documents/Other.xml"] = files[parent].replace(b">Replacement<", b">Other<")
        if problem == "orphan":
            files[parent] = files[parent].replace(b"<Form>Changed</Form>", b"")
        if problem == "broken":
            files[parent] = b"<bad>"

    pair, name = history(tmp_path, monkeypatch, make_generation, alter=alter)
    original = read(pair)
    if problem in {"copy", "duplicate", "broken"}:
        denied("GIT_MODULE_IDENTITY_UNAVAILABLE", pair, **pair.selected, follow_plan_module=name,
               expect_plan_id=original["plan"]["plan_id"])
    else:
        proof = follow(pair, original, name)
        assert proof["state"] == "presence_changed" and proof["locations"]["current"] is None
        assert proof["current"] is None and not proof["objects_match"]
    assert read(pair) == original


@native
@pytest.mark.parametrize("same_role", [True, False])
def test_object_module_does_not_turn_into_manager_module(tmp_path, monkeypatch, make_generation, same_role):
    name = "Documents/Order/Ext/ObjectModule.bsl"
    renamed = moved_name(name)
    if not same_role:
        renamed = renamed.replace("ObjectModule", "ManagerModule")
    data = BOUND_FORM[1]["Documents/Order.xml"]
    extra = {"Documents/Order.xml": data, name: LOCAL}
    local = {"Documents/Replacement.xml": data.replace(b">Order<", b">Replacement<"), renamed: LOCAL}
    pair = triple(tmp_path, monkeypatch, make_generation, "sha256", extra=extra,
                  source_format="designer_xml", local=local, incoming={name: INCOMING})
    plan = read(pair)
    proof = follow(pair, plan, name)
    if same_role:
        assert proof["state"] == "path_changed" and proof["locations"]["current"] == renamed
        assert proof["current"]["identity"]["owner"] is None
    else:
        assert proof["state"] == "presence_changed" and proof["current"] is None


@native
def test_moves_consume_each_source_once_and_lose_access_before_the_result(tmp_path, monkeypatch, make_generation):
    from project_access_test_support import revoke_membership
    from rentgen_core import _posix_snapshot_session as posix
    pair, name = history(tmp_path, monkeypatch, make_generation)
    before = read(pair)
    selected = dict(**pair.selected, follow_plan_module=name, expect_plan_id=before["plan"]["plan_id"])
    denied("GIT_BASE_INVALID", pair, **selected, plan_module=name)
    denied("GIT_PLAN_SELECTION_MISMATCH", pair, **(selected | {"follow_plan_module": moved_name(name)}))
    denied("GIT_PLAN_SELECTION_MISMATCH", pair, **(selected | {"expect_plan_id": before["evidence_id"]}))
    original = posix._PosixSnapshotSession.read_source
    counts = {}
    revoke = False
    revoked = []

    def trace(self, ref):
        data = original(self, ref)
        key = ref.snapshot.snapshot_id, ref.relative_path
        counts[key] = counts.get(key, 0) + 1
        if revoke and ref.snapshot == pair.current.snapshot and ref.relative_path == moved_name(name):
            with pair.first.state.transaction(pair.first.owner, write=True) as tx:
                revoke_membership(tx, pair.first.principal)
            revoked.append(True)
        return data

    monkeypatch.setattr(posix._PosixSnapshotSession, "read_source", trace)
    proof = follow(pair, before, name)
    assert proof["state"] == "path_changed"
    assert counts == {(s.snapshot.snapshot_id, p): 1 for s in [pair.first, pair.current, pair.second] for p in s.contents}
    revoke = True
    denied("PROJECT_FORBIDDEN", pair, **selected)
    assert revoked == [True]


@native
@pytest.mark.skipif(not os.environ.get("RENTGEN_TEST_WORKBENCH_WASM"), reason="Requires the built editor runtime")
def test_editor_checks_a_move_across_pages_even_after_a_new_review_hash(tmp_path, monkeypatch, make_generation):
    from dataclasses import asdict
    import json
    from pathlib import Path
    import shutil
    import subprocess
    from test_retained_git_base import arguments, sha
    from test_semantic_core import private_launcher

    pair, old = history(tmp_path, monkeypatch, make_generation, split=True)
    report = read(pair)
    pin = report["plan"]["plan_id"]
    args = dict(**pair.selected, follow_plan_module=old, expect_plan_id=pin)
    cmd = arguments(pair, private_launcher(tmp_path), **args)
    called = subprocess.run(cmd, cwd=tmp_path, capture_output=True, timeout=60, check=True)
    payload = json.loads(called.stdout)["result"]
    assert payload["git_base"] == report
    assert payload["module_review"] == follow(pair, report, old)
    for bad in [("--follow-plan-module", old), ("--plan-module", old)]:
        result = subprocess.run([*cmd, *bad], cwd=tmp_path, capture_output=True, timeout=60)
        assert result.returncode != 0 and b'"module_review"' not in result.stdout
    request = dict(selection=dict(project_id=pair.ctx.project_id,
        head=asdict(pair.runtime.head(pair.ctx.principal, pair.ctx.project_id)),
        **{k: pair.params[k] for k in ("base_snapshot", "snapshot", "git_sha256", "base_commit", "tip_commit")}),
        **pair.selected, module=dict(path=old, plan_id=pin, follow_moves=True))
    wasm = Path(os.environ["RENTGEN_TEST_WORKBENCH_WASM"]).resolve(strict=True)
    shutil.copyfile(wasm, tmp_path / "workbench.wasm")
    driver = """
const fs = require('node:fs');
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const {loadIndex} = require('./integrations/vscode-rentgen/lib/rust-index.cjs');
const [dir, hash] = process.argv.slice(1);
loadIndex(dir, hash).then(runtime=>{
  const {request,report} = JSON.parse(fs.readFileSync(0,'utf8'));
  const verify = (req,body)=>runtime.correlateGitFiles(req,body);
  const digest=value=>createHash('sha256').update(JSON.stringify(value)).digest('hex');
  const view=verify(request,report);
  assert.deepEqual(view.module_review,report.module_review);
  for(const op of [r=>delete r.follow_moves, r=>r.follow_moves=null, r=>r.follow_moves=false,
      r=>r.follow_moves=1, r=>r.path=report.module_review.locations.current]){
    const request2=structuredClone(request);
    op(request2.module);
    assert.throws(()=>verify(request2,report),/GIT_BASE_MISMATCH/);
  }
  for(const op of [
    r=>r.move_pages=[], r=>r.move_pages.push(r.move_pages[0]), r=>r.move_pages[0].offset=0,
    r=>r.move_pages[0].items.reverse(), r=>r.move_pages[0].items.pop(), r=>r.move_pages[0].unsafe=true,
    r=>r.move_pages[0].items[0].path='fake.bsl', r=>r.move_pages[0].items[0].action='same_change',
    r=>r.locations.current=r.path, r=>r.locations.current=null, r=>r.current=null,
    r=>r.current.identity.owner.uuid=r.current.identity.object.uuid, r=>r.current.identity.sha256='0'.repeat(64),
    r=>r.current.layer_root='other', r=>r.current.module_input_id='e'.repeat(64),
    r=>r.current=r.upstream, r=>r.current.identity.path=r.base.identity.path,
    r=>r.state='same_identity', r=>r.schema=1, r=>r.write_allowed=true]){
    const body=structuredClone(report);
    const proof=body.module_review;
    op(proof);
    delete proof.review_id;
    proof.review_id=digest(proof);
    assert.throws(()=>verify(request,body),/GIT_BASE_MISMATCH/);
  }
  process.stdout.write(JSON.stringify(view.module_display));
}).catch(e=>{ console.error(e.message); process.exitCode=1; });
"""
    check = subprocess.run(["node", "-e", driver, tmp_path, sha(wasm.read_bytes())],
                           cwd=Path(__file__).resolve().parents[2], timeout=45, capture_output=True,
                           input=json.dumps(dict(request=request, report=payload), sort_keys=True).encode())
    assert check.returncode == 0, check.stderr[:350]
    display = json.loads(check.stdout)
    assert "Путь модуля изменился" in display["message"]
    for name in [old, moved_name(old), FORM_ID, OWNER_ID]:
        assert name in display["detail"]


@native
@pytest.mark.parametrize("same", [False, True])
def test_one_or_two_new_locations_across_three_changed_pages(tmp_path, monkeypatch, make_generation, same):
    from test_semantic_core import FORM_BSL

    def moved(owner, form, text):
        return {k.replace("Order", owner).replace("Item", form):
                (text if k == FORM_MODULE else v.replace(b"Order", owner.encode()).replace(b"Item", form.encode()))
                for k, v in BOUND_FORM[1].items()}

    old = BOUND_FORM[1]
    local = moved("Replacement", "Changed", LOCAL)
    local.update({f"Documents/Padding/{i:03}": b"data" for i in range(132)})
    incoming = {k: None for k in old}
    incoming.update(moved("Replacement", "Changed", INCOMING) if same else moved("Written", "Other", INCOMING))
    incoming.update({f"Documents/Split/{i:03}": b"other" for i in range(132)})
    pair = triple(tmp_path, monkeypatch, make_generation, extra=old, source_format="designer_xml",
                  local=local, incoming=incoming)
    assert (pair.root / FORM_MODULE).read_bytes() == FORM_BSL
    plan = read(pair)
    proof = follow(pair, plan, FORM_MODULE)
    assert proof["state"] == ("path_changed" if same else "path_conflict")
    assert proof["locations"]["base"] == FORM_MODULE
    assert proof["locations"]["current"] == moved_name(FORM_MODULE)
    new_path = FORM_MODULE.replace("Order", "Written").replace("Item", "Other")
    assert proof["locations"]["upstream"] == (moved_name(FORM_MODULE) if same else new_path)
    assert [p["offset"] for p in proof["move_pages"]] == ([128] if same else [128, 256])
    assert proof["objects_match"] and proof["owners_match"] and not proof["descriptors_match"]
    assert proof["action"] == "same_change"  # both sides removed the old path
    assert len({proof[s]["module_input_id"] for s in ("base", "current", "upstream")}) == 3
    assert read(pair) == plan
