"""A descriptor can change while the linked BSL is absent from the changed page."""
import os

import pytest

from test_git_module_review import EXTRA_ID, LOCAL
from test_posix_snapshot_session import make_generation
from test_retained_git_plan import denied, read, stable_hash, triple
from test_semantic_core import BOUND_FORM, FORM_ID, FORM_MDO, FORM_MODULE, OWNER_ID, native


ROOT = "Documents/Order.xml"
CHILD = "Documents/Order/Forms/Item.xml"
MDO = "Documents/Order/Order.mdo"


def description_history(tmp_path, monkeypatch, make_generation, descriptor, *, change=None, split=False, pad_to=None):
    edt = descriptor == MDO
    name = FORM_MODULE.replace("Ext/Form/", "") if edt else FORM_MODULE
    files = {MDO: FORM_MDO, name: b"Procedure Open()\nEndProcedure\n"} if edt else dict(BOUND_FORM[1])
    if pad_to:
        files.update({f"Templates/F{i:04}.bin": b"x"*8192 for i in range(pad_to - 3 - len(files))})
    local = {**files, descriptor: files[descriptor] + b"\n"}
    if split:
        local.update({f"Before/Padding/{i:03}.dat": b"x" for i in range(132)})
    if change:
        change(local)
    pair = triple(tmp_path, monkeypatch, make_generation, source_format="edt" if edt else "designer_xml",
                  extra=files, local=local, incoming={descriptor: files[descriptor] + b"\n\n"})
    return pair, name


def check_description(pair, page, path, **extra):
    params = dict(pair.params, **pair.selected, plan_descriptor=path, expect_plan_id=page["plan"]["plan_id"])
    result = pair.runtime.snapshot_git_base(pair.ctx, **(params | extra))
    assert result["git_base"] == page
    review = result["module_review"]
    assert review["scope"] == "git-descriptor-review-v1" and review["schema"] == 1
    assert review["review_id"] == stable_hash({k: v for k, v in review.items() if k != "review_id"})
    assert review["vendor_verified"] is review["write_allowed"] is review["live_verified"] is False
    return review


@native
@pytest.mark.parametrize("descriptor", [ROOT, CHILD, MDO])
def test_changed_descriptor_can_reference_a_byte_identical_module(tmp_path, monkeypatch, make_generation, descriptor):
    pair, name = description_history(tmp_path, monkeypatch, make_generation, descriptor)
    page = read(pair)
    assert name not in {r["path"] for r in page["plan"]["items"]}
    denied("GIT_PLAN_SELECTION_MISMATCH", pair, **pair.selected, plan_module=name,
           expect_plan_id=page["plan"]["plan_id"])
    review = check_description(pair, page, descriptor)
    assert review["path"] == descriptor and review["action"] == "conflict"
    assert review["plan_id"] == page["plan"]["plan_id"] and review["evidence_id"] == page["evidence_id"]
    link, = review["modules"]
    assert link["path"] == name and link["state"] == "same_identity"
    assert link["same_bsl"] and not link["descriptors_match"]
    selected = next(item for item in page["plan"]["items"] if item["path"] == descriptor)
    roles = ["base", "current", "upstream"]
    assert len({link[r]["module_input_id"] for r in roles}) == 3
    assert len({link[r]["identity"]["sha256"] for r in roles}) == 1
    for role in roles:
        identity = link[role]["identity"]
        assert identity["snapshot"] == page[role]["snapshot"]["snapshot_id"]
        assert identity["object"]["uuid"] == FORM_ID and identity["owner"]["uuid"] == OWNER_ID
        obj = identity["object" if descriptor == CHILD else "owner"]
        assert obj["path"] == "base/" + descriptor and obj["sha256"] == selected[role]["sha256"]
    assert read(pair) == page


@native
@pytest.mark.parametrize(("descriptor", "replaced", "state"), [
    (ROOT, OWNER_ID, "owner_changed"), (CHILD, FORM_ID, "object_changed"),
    (MDO, OWNER_ID, "owner_changed"), (MDO, FORM_ID, "object_changed"),
])
def test_same_path_and_bsl_do_not_mask_a_recreated_object(tmp_path, monkeypatch, make_generation,
                                                         descriptor, replaced, state):
    def replace_id(local):
        raw = local[descriptor]
        local[descriptor] = raw.replace(replaced.encode(), EXTRA_ID.encode()).replace(
            replaced.upper().encode(), EXTRA_ID.encode())
        assert local[descriptor] != raw

    pair, _ = description_history(tmp_path, monkeypatch, make_generation, descriptor, change=replace_id)
    page = read(pair)
    link, = check_description(pair, page, descriptor)["modules"]
    assert link["same_bsl"] is True and link["state"] == state
    assert link["owners_match"] == (replaced != OWNER_ID)
    assert link["objects_match"] == (replaced != FORM_ID)


@native
def test_a_descriptor_links_several_roles_without_rereading_the_snapshot(tmp_path, monkeypatch, make_generation):
    from project_access_test_support import revoke_membership
    from rentgen_core import _posix_snapshot_session as posix
    obj = "Documents/Order/Ext/ObjectModule.bsl"
    mgr = "Documents/Order/Ext/ManagerModule.bsl"
    base = {**BOUND_FORM[1], obj: LOCAL, mgr: LOCAL}
    local = {**base, ROOT: base[ROOT].replace(b"</Properties>", b"<Synonym>Order card</Synonym></Properties>"),
             obj: LOCAL + b"// extra\n"}
    del local[mgr]
    pair = triple(tmp_path, monkeypatch, make_generation, source_format="designer_xml", extra=base, local=local)
    page = read(pair)
    counts, revoked = {}, []
    revoke = False
    original = posix._PosixSnapshotSession.read_source

    def trace(self, ref):
        raw = original(self, ref)
        key = ref.snapshot.snapshot_id, ref.relative_path
        counts[key] = counts.get(key, 0) + 1
        if revoke and ref.snapshot == pair.current.snapshot and ref.relative_path == FORM_MODULE:
            with pair.first.state.transaction(pair.first.owner, write=True) as tx:
                revoke_membership(tx, pair.first.principal)
            revoked.append(True)
        return raw

    monkeypatch.setattr(posix._PosixSnapshotSession, "read_source", trace)
    review = check_description(pair, page, ROOT)
    assert counts == {(s.snapshot.snapshot_id, k): 1 for s in [pair.first, pair.current, pair.second] for k in s.contents}
    manager, document, form = review["modules"]
    assert [r["path"] for r in review["modules"]] == [mgr, obj, FORM_MODULE]
    assert manager["state"] == "presence_changed" and manager["current"] is None and not manager["same_bsl"]
    assert document["state"] == "same_identity" and not document["same_bsl"] and not document["descriptors_match"]
    assert form["same_bsl"] and not form["descriptors_match"]
    assert read(pair) == page
    revoke = True
    denied("PROJECT_FORBIDDEN", pair, **pair.selected, plan_descriptor=ROOT, expect_plan_id=page["plan"]["plan_id"])
    assert revoked == [True]


@native
@pytest.mark.parametrize("problem", ["duplicate", "bad_owner", "bad_form", "orphan"])
def test_an_unbound_child_is_not_part_of_a_partial_answer(tmp_path, monkeypatch, make_generation, problem):
    def damage(local):
        if problem == "duplicate":
            local["Documents/Twin.xml"] = local[ROOT].replace(b">Order<", b">Twin<")
        if problem == "bad_owner":
            local[ROOT] = b"<broken>"
        if problem == "bad_form":
            local[CHILD] = b"<broken>"
        if problem == "orphan":
            local[ROOT] = local[ROOT].replace(b"<Form>Item</Form>", b"")
        local["Documents/Order/Ext/ObjectModule.bsl"] = LOCAL

    pair, _ = description_history(tmp_path, monkeypatch, make_generation, ROOT, change=damage)
    page = read(pair)
    denied("GIT_MODULE_IDENTITY_UNAVAILABLE", pair, **pair.selected,
           plan_descriptor=ROOT, expect_plan_id=page["plan"]["plan_id"])
    assert read(pair) == page


@native
def test_descriptor_needs_the_right_page_and_one_explicit_mode(tmp_path, monkeypatch, make_generation):
    pair, name = description_history(tmp_path, monkeypatch, make_generation, CHILD, split=True)
    page = read(pair)
    pin, cursor = page["plan"]["plan_id"], page["plan"]["next_cursor"]
    assert cursor
    selected = dict(**pair.selected, plan_descriptor=CHILD, expect_plan_id=pin)
    denied("GIT_PLAN_SELECTION_MISMATCH", pair, **selected)
    for bad in ({"expect_plan_id": page["evidence_id"]}, {"plan_descriptor": ROOT}):
        denied("GIT_PLAN_SELECTION_MISMATCH", pair, **(selected | bad), plan_cursor=cursor)
    for bad in ({"plan_descriptor": name}, {"plan_descriptor": "unsafe/../obj.xml"},
                {"plan_descriptor": "obj.mdo.bak"}, {"plan_module": name}, {"follow_plan_module": name},
                {"expect_plan_id": None}):
        denied("GIT_BASE_INVALID", pair, **(selected | bad), plan_cursor=cursor)
    target = read(pair, plan_cursor=cursor)
    assert check_description(pair, target, CHILD, plan_cursor=cursor)["modules"][0]["path"] == name
    assert read(pair) == page


@native
@pytest.mark.skipif(not os.environ.get("RENTGEN_TEST_WORKBENCH_WASM"), reason="Requires the built editor runtime")
def test_descriptor_page_goes_through_cli_and_wasm(tmp_path, monkeypatch, make_generation):
    from dataclasses import asdict
    import json
    from pathlib import Path
    import shutil
    import subprocess
    from test_retained_git_base import arguments, sha
    from test_semantic_core import private_launcher

    pair, name = description_history(tmp_path, monkeypatch, make_generation, CHILD, split=True)
    cursor = read(pair)["plan"]["next_cursor"]
    page = read(pair, plan_cursor=cursor)
    pin = page["plan"]["plan_id"]
    options = dict(**pair.selected, plan_cursor=cursor, plan_descriptor=CHILD, expect_plan_id=pin)
    args = arguments(pair, private_launcher(tmp_path), **options)
    called = subprocess.run(args, cwd=tmp_path, capture_output=True, timeout=90, check=True)
    result = json.loads(called.stdout)["result"]
    assert result["git_base"] == page
    assert result["module_review"] == check_description(pair, page, CHILD, plan_cursor=cursor)
    for bad in [("--plan-descriptor", CHILD), ("--plan-module", name), ("--follow-plan-module", name)]:
        invalid = subprocess.run([*args, *bad], cwd=tmp_path, capture_output=True, timeout=60)
        assert invalid.returncode and b'"module_review"' not in invalid.stdout
    request = dict(selection=dict(project_id=pair.ctx.project_id,
        head=asdict(pair.runtime.head(pair.ctx.principal, pair.ctx.project_id)),
        **{k: pair.params[k] for k in ("base_snapshot", "snapshot", "git_sha256", "base_commit", "tip_commit")}),
        **pair.selected, cursor=cursor, module=dict(path=CHILD, plan_id=pin, descriptor=True))
    wasm = Path(os.environ["RENTGEN_TEST_WORKBENCH_WASM"]).resolve(strict=True)
    shutil.copyfile(wasm, tmp_path / "workbench.wasm")
    driver = """
const fs=require('node:fs');
const assert=require('node:assert/strict');
const {createHash}=require('node:crypto');
const {loadIndex}=require('./integrations/vscode-rentgen/lib/rust-index.cjs');
const [dir, hash]=process.argv.slice(1);
loadIndex(dir,hash).then(runtime=>{
  const {request,result}=JSON.parse(fs.readFileSync(0,'utf8'));
  const verify=(q,r)=>runtime.correlateGitFiles(q,r);
  const view=verify(request,result);
  assert.deepEqual(view.module_review,result.module_review);
  for(const op of [q=>delete q.cursor,q=>q.module.path='Other.xml',q=>delete q.module.descriptor,
     q=>q.module.descriptor=null,q=>q.module.descriptor=false,q=>q.module.descriptor=1,
     q=>q.module.follow_moves=true,q=>q.module.plan_id=result.git_base.evidence_id]){
    const q=structuredClone(request);
    op(q);
    assert.throws(()=>verify(q,result),/GIT_BASE_MISMATCH/);
  }
  for(const op of [
    r=>r.modules=[], r=>r.modules.push(r.modules[0]), r=>r.modules[0].path='fake.bsl',
    r=>r.modules[0].same_bsl=false, r=>r.modules[0].state='owner_changed',
    r=>r.modules[0].owners_match=false,r=>r.modules[0].base=null,r=>delete r.modules[0].current,
    r=>r.modules[0].base.module_input_id='e'.repeat(64),
    r=>r.modules[0].current.identity.object.sha256='1'.repeat(64),
    r=>r.modules[0].current.identity.owner.uuid=r.modules[0].current.identity.object.uuid,
    r=>r.modules[0].current=r.modules[0].base,r=>r.modules[0].current.layer_root='other',
    r=>r.action='keep_current',r=>r.modules[0].unknown=1,r=>r.write_allowed=true,
    r=>r.vendor_verified=true,r=>r.path='bogus.xml',r=>r.scope='git-module-review-v1']){
    const r=structuredClone(result);
    const summary=r.module_review;
    op(summary);
    delete summary.review_id;
    summary.review_id=createHash('sha256').update(JSON.stringify(summary)).digest('hex');
    assert.throws(()=>verify(request,r),/GIT_BASE_MISMATCH/);
  }
  process.stdout.write(JSON.stringify(view.module_display));
}).catch(e=>{ console.error(e.message); process.exitCode=1; });
"""
    check = subprocess.run(["node", "-e", driver, tmp_path, sha(wasm.read_bytes())],
                           cwd=Path(__file__).resolve().parents[2], timeout=45, capture_output=True,
                           input=json.dumps(dict(request=request, result=result), sort_keys=True).encode())
    assert check.returncode == 0, check.stderr[:350]
    display = json.loads(check.stdout)
    assert name in display["detail"] and "BSL совпадает" in display["detail"]
    assert "Только чтение" in display["detail"]
    assert OWNER_ID in display["detail"] and FORM_ID in display["detail"]


def cards(n, prefix="Card"):
    from uuid import UUID
    forms = [(f"{prefix}{k:02}", str(UUID(int=1001+k))) for k in range(n)]
    children = "".join("<Form>"+name+"</Form>" for name, _ in forms).encode()
    files = {ROOT: BOUND_FORM[1][ROOT].replace(b"<Form>Item</Form>", children)}
    for name, uuid in forms:
        files[CHILD.replace("Item", name)] = BOUND_FORM[1][CHILD].replace(b"Item", name.encode()).replace(
            FORM_ID.upper().encode(), uuid.encode())
        files[FORM_MODULE.replace("Item", name)] = LOCAL
    return files


@native
@pytest.mark.parametrize("n", [32, 33])
def test_no_truncation_at_the_descriptor_limit(tmp_path, monkeypatch, make_generation, n):
    files = cards(n)
    pair = triple(tmp_path, monkeypatch, make_generation, extra=files, source_format="designer_xml",
                  local={**files, ROOT: files[ROOT] + b"\n"})
    page = read(pair)
    if n == 32:
        links = check_description(pair, page, ROOT)["modules"]
        assert [link["path"] for link in links] == sorted(path for path in files if path.endswith(".bsl"))
        assert all(link["same_bsl"] and link["state"] == "same_identity" for link in links)
    else:
        denied("GIT_DESCRIPTOR_LIMIT", pair, **pair.selected,
               plan_descriptor=ROOT, expect_plan_id=page["plan"]["plan_id"])
    assert read(pair) == page


@native
def test_limit_counts_the_union_even_when_each_snapshot_fits(tmp_path, monkeypatch, make_generation):
    original, local, new = [cards(11, prefix) for prefix in ("Old", "Current", "New")]
    removed = {name: None for name in original if name not in new}
    pair = triple(tmp_path, monkeypatch, make_generation, extra=original, source_format="designer_xml",
                  local=local, incoming={**removed, **new})
    page = read(pair)
    assert any(row["path"] == ROOT for row in page["plan"]["items"])
    denied("GIT_DESCRIPTOR_LIMIT", pair, **pair.selected,
           plan_descriptor=ROOT, expect_plan_id=page["plan"]["plan_id"])
    assert read(pair) == page


@native
@pytest.mark.parametrize("moving", [False, True], ids=["descriptor", "rename"])
def test_selected_bsl_must_be_readable_by_module_source(tmp_path, monkeypatch, make_generation, moving):
    from rentgen_core.errors import CoreError
    from test_git_module_moves import history, moved_name
    name = moved_name(FORM_MODULE) if moving else FORM_MODULE

    def change(files):
        files[name] = b"\xff\xfeB\x00S\x00L\x00"

    if moving:
        pair, old = history(tmp_path, monkeypatch, make_generation, alter=change)
        selector = {"follow_plan_module": old}
    else:
        pair, _ = description_history(tmp_path, monkeypatch, make_generation, CHILD, change=change)
        selector = {"plan_descriptor": CHILD}
    expected = read(pair)
    config = pair.params["semantic_module"], pair.params["semantic_sha256"], tmp_path / "private"
    with pytest.raises(CoreError) as failure:
        pair.runtime.module_source(pair.ctx, pair.selected["current_snapshot"], config,
                                   "base/" + name, verify_inputs=True)
    assert failure.value.code == "SEMANTIC_INVALID_SOURCE"
    denied("GIT_MODULE_IDENTITY_UNAVAILABLE", pair, **pair.selected,
           expect_plan_id=expected["plan"]["plan_id"], **selector)
    assert read(pair) == expected


@native
def test_unrelated_module_with_opaque_bytes_does_not_block_the_selected_form(tmp_path, monkeypatch, make_generation):
    from test_git_module_moves import history, follow

    def change(files):
        files["CommonModules/Other/Ext/Module.bsl"] = b"\xff"

    pair, _ = description_history(tmp_path, monkeypatch, make_generation, CHILD, change=change)
    assert check_description(pair, read(pair), CHILD)["modules"][0]["same_bsl"]
    # Build the second repository under another owned test directory.
    other = tmp_path / "rename"
    other.mkdir()
    pair, old = history(other, monkeypatch, make_generation, alter=change)
    assert follow(pair, read(pair), old)["state"] == "path_changed"
