"""Run the installed editor's three-layer history through Core on POSIX."""
from dataclasses import asdict
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from types import SimpleNamespace
from uuid import uuid4

import pytest

from project_access_test_support import grant_membership, revoke_membership
from rentgen_core import _sqlite, capabilities, resolver
from rentgen_core.context import Principal
from rentgen_core.local import LocalRuntime
from rentgen_core.registry import ProjectRegistry
from rentgen_core.source_configuration import SourceLayerSpec
import test_linux_capture as capture
from test_linux_capture import scanner
from test_posix_generation import PROJECT, project
from test_retained_git_base import arguments, sha
from test_semantic_core import native, private_launcher


def mac_capture(tmp_path, project, monkeypatch):
    """Use internal POSIX storage and the supplied scanner on macOS, without Linux supervision."""
    from rentgen_core._linux_scanner import LinuxScannerOutput
    from rentgen_graph.posix_snapshot_adapter import PosixGraphLimits, build_posix_graph_bundle

    executable = Path(os.environ["RENTGEN_TEST_POSIX_SCANNER"]).resolve(strict=True)

    def scan(captured):
        coverage = tmp_path / str(uuid4())
        data = subprocess.check_output([executable, "-workers", "1", "-mode", "callgraph-strict",
            "-coverage", coverage, project.source], timeout=30, stdin=subprocess.DEVNULL)
        output = LinuxScannerOutput(data, coverage.read_bytes(), sha(executable.read_bytes()))
        return build_posix_graph_bundle(captured, output,
            limits=PosixGraphLimits(image_buffer_budget=256*1024**2), authorize=captured.checkpoint)

    monkeypatch.setattr(capture, "bundle", scan)
    return capture.commit(capture.proof(project))


require_editor = pytest.mark.skipif(not os.getenv("RENTGEN_TEST_EDITOR_GIT") or
    (sys.platform == "darwin" and not os.getenv("RENTGEN_TEST_POSIX_SCANNER")),
    reason="Requires editor_git and the matching scanner")


def editor_history(tmp_path, project, request, monkeypatch, *, upstream_name=None):
    root = tmp_path.resolve()
    spec = importlib.util.spec_from_file_location("editor_inputs", Path(__file__).resolve().parents[2] /
        "scripts/verification/editor_workbench/fixture.py")
    fixture = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(fixture)
    exe = Path(os.environ["RENTGEN_TEST_EDITOR_GIT"]).resolve(strict=True)
    project.source = source = root / "editor"
    source.mkdir()
    fixture.write_sources(source)
    with project.state.transaction(project.owner, write=True) as tx:
        grant_membership(tx, Principal("reader", "local_os"), {"project:read", "analysis:run"})
        tx.configure_source_layers((
            SourceLayerSpec("base", 0, "base", "base", "designer_xml"),
            SourceLayerSpec("addon", 1, "extension", "addon", "designer_xml"),
            SourceLayerSpec("edt", 2, "extension", "edt", "edt"),
        ), expected_revision=1, source_root=source)
        project.head = tx.get_project_head()
    ctx = capture.context(project)

    def save():
        if sys.platform == "linux":
            driver = request.getfixturevalue("scanner")
            result = driver.capture(ctx, expected_head=project.head, operation_id=str(uuid4()))
        else:
            result = mac_capture(root, project, monkeypatch)
        project.head = result.head
        return result.snapshot.snapshot_id

    fixture.fixture_version(exe, source, "--ancestor")
    ancestor = save()
    fixture.fixture_version(exe, source, "--restore")
    first = save()
    git, commits = fixture.prepare_git(source, exe)
    (source / "base" / fixture.MODULE).write_bytes(fixture.LATER.encode())
    current = save()
    (source / "base" / fixture.UPDATE_PATH).write_bytes(
        fixture.UPDATE_BASE.replace("Return 20;", "Return 21;").encode())
    if upstream_name is not None:
        # Only change this fresh fixture. Keep the pinned current commit and
        # the earlier common ancestor. Never check out files or run hooks.
        assert upstream_name in {"WorkbenchProbe", "PartnerProbe"}
        folder = source / "addon/CommonModules"
        (source / "base/CommonModules").rename(folder)
        if upstream_name != "WorkbenchProbe":
            doc = folder / "WorkbenchProbe.xml"
            updated = doc.read_bytes().replace(b"WorkbenchProbe", upstream_name.encode())
            doc.rename(folder / (upstream_name + ".xml"))
            (folder / (upstream_name + ".xml")).write_bytes(updated)
            (folder / "WorkbenchProbe").rename(folder / upstream_name)

        def invoke(*args):
            return subprocess.check_output([git["executable"], "-c", "core.hooksPath=/dev/null",
                "-c", "core.fsmonitor=false", "-c", "core.autocrlf=false",
                "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", *args],
                cwd=source, timeout=20, stdin=subprocess.DEVNULL, env={"PATH": os.environ["PATH"],
                "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
                "GIT_ATTR_NOSYSTEM": "1", "GIT_TERMINAL_PROMPT": "0"}).strip().decode()

        invoke("add", "--all", "--", "base", "addon")
        branch = invoke("commit-tree", invoke("write-tree"), "-m", "incoming layer",
                        "-p", commits["ancestor_commit"])
        invoke("update-ref", "refs/heads/fixture", branch, commits["tip_commit"])
        commits["tip_commit"] = branch
    tip = save()
    assert len({ancestor, first, current, tip}) == 4

    if sys.platform == "darwin":
        monkeypatch.setattr(capabilities, "_platform", "linux")
        monkeypatch.setattr(resolver, "sys", SimpleNamespace(platform="linux"))
    registry = ProjectRegistry.create(root / "registry.sqlite3")
    with _sqlite.transaction(registry.path, write=True) as db:
        db.execute("INSERT INTO projects VALUES (?,?,?,?)",
                   (PROJECT, str(source), str(project.state_root), "Editor history"))
    runtime = LocalRuntime(registry.path)
    lib = Path(os.environ["RENTGEN_SEMANTIC_MODULE"]).resolve(strict=True)
    pins = dict(base_snapshot=ancestor, current_snapshot=current, snapshot=tip,
        base_commit=commits["ancestor_commit"], current_commit=commits["renamed_commit"],
        tip_commit=commits["tip_commit"], repository=source, git_executable=Path(git["executable"]),
        git_sha256=git["sha256"], semantic_module=lib, semantic_sha256=sha(lib.read_bytes()))
    page = runtime.snapshot_git_base(ctx, **pins)["git_base"]
    return SimpleNamespace(fixture=fixture, runtime=runtime, ctx=ctx, params=pins, page=page, lib=lib)


@native
@require_editor
def test_earlier_name_and_unchanged_modules_in_two_extensions(tmp_path, project, request, monkeypatch):
    setup = editor_history(tmp_path, project, request, monkeypatch)
    root, fixture, lib = tmp_path.resolve(), setup.fixture, setup.lib
    runtime, ctx, pins, page = setup.runtime, setup.ctx, setup.params, setup.page
    plan = page["plan"]
    assert plan["total_paths"] == 19
    assert plan["counts"] == dict(unchanged=6, same_change=12, take_upstream=0, keep_current=0, conflict=1)
    checked = set()
    cache = root / "inputs"
    cache.mkdir(mode=0o700)
    config = lib, pins["semantic_sha256"], cache
    for option, path, module, uuid in [
        ("follow_plan_module", "base/" + fixture.MODULE.replace("/Item/", "/Entry/"),
         "base/" + fixture.MODULE, "adc52bb8-354f-427a-9de7-0e6dc8114a01"),
        ("plan_descriptor", "addon/Documents/Order.xml", "addon/" + fixture.MODULE,
         "adc52bb8-354f-427a-9de7-0e6dc8114a02"),
        ("plan_descriptor", "edt/Catalogs/EdtProducts/EdtProducts.mdo",
         "edt/Catalogs/EdtProducts/Forms/Item/Module.bsl", "512b3395-962c-45c1-873c-999123d430c9"),
    ]:
        result = runtime.snapshot_git_base(ctx, **pins, expect_plan_id=plan["plan_id"], **{option: path})
        assert result["git_base"] == page
        view = result["module_review"]
        assert view["action"] == "same_change" and view["write_allowed"] is False
        if option == "plan_descriptor":
            link, = view["modules"]
            assert link["path"] == module and link["same_bsl"] and link["state"] == "same_identity"
            assert all(item["path"] != module for item in plan["items"])
        else:
            link = view
            assert link["state"] == "path_changed"
            assert link["locations"] == dict(base=path, current=module, upstream=module)
        assert link["objects_match"] and link["owners_match"] and not link["descriptors_match"]
        for role in ("base", "current", "upstream"):
            assert link[role]["identity"]["object"]["uuid"] == uuid
            snapshot = page[role]["snapshot"]["snapshot_id"]
            expected = path if option == "follow_plan_module" and role == "base" else module
            reopened = runtime.module_source(ctx, snapshot, config, expected, verify_inputs=True)["module_source"]
            assert link[role]["identity"]["snapshot"] == snapshot
            for key in ("identity", "module_input_id"):
                assert link[role][key] == reopened[key]
            checked.add(link[role]["module_input_id"])
    assert len(checked) == 9
    check_layer_move(fixture, runtime, ctx, pins, page, config, checked)
    assert len(checked) == 12
    assert runtime.snapshot_git_base(ctx, **pins)["git_base"] == page


def check_layer_move(fixture, runtime, ctx, pins, page, config, checked):
    from rentgen_core.errors import CoreError
    original, target = "addon/" + fixture.UPDATE_PATH, "base/" + fixture.UPDATE_PATH
    selected = dict(follow_plan_module=original, expect_plan_id=page["plan"]["plan_id"])
    standard = runtime.snapshot_git_base(ctx, **pins, **selected)
    prior = standard["module_review"]
    assert prior["schema"] == 2 and prior["state"] == "presence_changed"
    assert prior["locations"] == dict(base=original, current=None, upstream=None)
    layers = dict(current_module_layer="base", upstream_module_layer="base")
    result = runtime.snapshot_git_base(ctx, **pins, **selected, **layers)
    review = result["module_review"]
    assert result["git_base"] == page and review["action"] == "same_change"
    assert review["scope"] == "git-module-review-v3" and review["schema"] == 3
    assert review["state"] == "layer_changed" and not review["layers_match"]
    assert review["locations"] == dict(base=original, current=target, upstream=target)
    assert review["target_layers"] == dict(current="base", upstream="base")
    assert review["objects_match"] and review["owners_match"] and review["descriptors_match"]
    assert all(review[key] is False for key in ("live_verified", "write_allowed", "vendor_verified"))
    assert next(row for row in page["plan"]["items"] if row["path"] == target)["action"] == "conflict"
    for role in ("base", "current", "upstream"):
        name = original if role == "base" else target
        side = review[role]
        assert side["layer_kind"] == ("extension" if role == "base" else "base")
        assert side["identity"]["object"]["uuid"] == "e907b315-5664-4ac4-b783-83cb92ddb542"
        snapshot = page[role]["snapshot"]["snapshot_id"]
        reopened = runtime.module_source(ctx, snapshot, config, name, verify_inputs=True)["module_source"]
        assert all(side[key] == reopened[key] for key in ("identity", "module_input_id"))
        checked.add(side["module_input_id"])
    assert review["current"]["identity"]["sha256"] != review["upstream"]["identity"]["sha256"]
    for bad, fail in [
        ({"current_module_layer": "addon"}, "GIT_LAYER_TARGET_UNAVAILABLE"),
        ({"upstream_module_layer": "edt"}, "GIT_LAYER_TARGET_UNAVAILABLE"),
        ({"current_module_layer": "other"}, "GIT_LAYER_TARGET_UNAVAILABLE"),
        ({"current_module_layer": "A/b"}, "GIT_BASE_INVALID"),
        ({"upstream_module_layer": ""}, "GIT_BASE_INVALID"),
        ({"expect_plan_id": page["evidence_id"]}, "GIT_PLAN_SELECTION_MISMATCH"),
    ]:
        with pytest.raises(CoreError) as error:
            runtime.snapshot_git_base(ctx, **pins, **(selected | layers | bad))
        assert error.value.code == fail
    for mode in ({}, {"plan_module": original}, {"plan_descriptor": "addon/Documents/Order.xml"}):
        with pytest.raises(CoreError) as error:
            runtime.snapshot_git_base(ctx, **pins, **mode, **layers, expect_plan_id=selected["expect_plan_id"])
        assert error.value.code == "GIT_BASE_INVALID"
    assert runtime.snapshot_git_base(ctx, **pins, **selected) == standard


@native
@require_editor
@pytest.mark.skipif(not os.getenv("RENTGEN_TEST_WORKBENCH_WASM"), reason="Built editor WASM is required")
def test_layer_transfer_agrees_in_cli_and_wasm(tmp_path, project, request, monkeypatch):
    pair = editor_history(tmp_path, project, request, monkeypatch)
    original = "addon/" + pair.fixture.UPDATE_PATH
    target = "base/" + pair.fixture.UPDATE_PATH
    pin = pair.page["plan"]["plan_id"]
    changes = dict(follow_plan_module=original, expect_plan_id=pin,
                   current_module_layer="base", upstream_module_layer="base")
    command = arguments(pair, private_launcher(tmp_path), **changes)
    trial = subprocess.run(command, cwd=tmp_path, capture_output=True, timeout=90, check=True)
    result = json.loads(trial.stdout)["result"]
    assert result == pair.runtime.snapshot_git_base(pair.ctx, **pair.params, **changes)
    for key in ("--current-module-layer", "--upstream-module-layer"):
        invalid = subprocess.run([*command, key, "addon"], cwd=tmp_path, capture_output=True, timeout=60)
        assert invalid.returncode and b'"module_review"' not in invalid.stdout

    selection = dict(project_id=PROJECT, head=asdict(pair.runtime.head(pair.ctx.principal, PROJECT)),
        **{k: pair.params[k] for k in ("base_snapshot", "snapshot", "git_sha256", "base_commit", "tip_commit")})
    query = dict(selection=selection, current_snapshot=pair.params["current_snapshot"],
        current_commit=pair.params["current_commit"], module=dict(path=original, plan_id=pin,
        follow_moves=True, current_layer="base", upstream_layer="base"))
    wasm = Path(os.environ["RENTGEN_TEST_WORKBENCH_WASM"]).resolve(strict=True)
    shutil.copyfile(wasm, tmp_path / "workbench.wasm")
    driver = """
const fs=require('node:fs');
const assert=require('node:assert/strict');
const {createHash}=require('node:crypto');
const {loadIndex}=require('./integrations/vscode-rentgen/lib/rust-index.cjs');
const [dir,hash]=process.argv.slice(1);
loadIndex(dir,hash).then(runtime=>{
  const {query,result}=JSON.parse(fs.readFileSync(0,'utf8'));
  const verify=(q,r)=>runtime.correlateGitFiles(q,r);
  const view=verify(query,result);
  assert.deepEqual(view.module_review,result.module_review);
  for(const op of [
    q=>delete q.current_layer,q=>q.upstream_layer='addon',q=>q.current_layer='other',
    q=>q.current_layer=null,q=>q.current_layer='',q=>q.upstream_layer=5,q=>q.current_layer='A/B',
    q=>delete q.follow_moves,q=>q.follow_moves=false,q=>q.descriptor=true,q=>q.plan_id='0'.repeat(64)]){
    const q=structuredClone(query);
    op(q.module);
    assert.throws(()=>verify(q,result),/GIT_BASE_MISMATCH/);
  }
  for(const op of [
    r=>delete r.target_layers,r=>r.target_layers.current='other',r=>r.target_layers.upstream=null,
    r=>r.locations.current=r.path,r=>r.current.layer_kind='extension',r=>r.base.layer_kind='base',
    r=>r.current.layer_root='other',r=>r.upstream.identity.path=r.base.identity.path,
    r=>r.current.module_input_id=r.base.module_input_id,r=>r.current.identity.object.uuid='0'.repeat(36),
    r=>r.upstream=r.current,r=>r.state='path_changed',r=>r.layers_match=true,r=>r.schema=2,
    r=>r.scope='git-module-review-v2',r=>r.live_verified=true,r=>r.vendor_verified=true,r=>r.write_allowed=true]){
    const r=structuredClone(result);
    const summary=r.module_review;
    op(summary);
    delete summary.review_id;
    summary.review_id=createHash('sha256').update(JSON.stringify(summary)).digest('hex');
    assert.throws(()=>verify(query,r),/GIT_BASE_MISMATCH/);
  }
  process.stdout.write(JSON.stringify(view.module_display));
}).catch(e=>{ console.error(e.stack); process.exitCode=1; });
"""
    replay = subprocess.run(["node", "-e", driver, tmp_path, sha(wasm.read_bytes())],
        cwd=Path(__file__).resolve().parents[2], capture_output=True, timeout=45,
        input=json.dumps(dict(query=query, result=result), sort_keys=True).encode())
    assert replay.returncode == 0, replay.stderr[:600]
    display = json.loads(replay.stdout)
    assert "В другом слое" in display["message"]
    assert original in display["detail"] and display["detail"].count(target) == 2
    assert "Только чтение" in display["detail"]
    with project.state.transaction(project.owner, write=True) as tx:
        revoke_membership(tx, Principal("reader", "local_os"))
    denied = subprocess.run(command, cwd=tmp_path, capture_output=True, timeout=60)
    assert denied.returncode and b'"module_review"' not in denied.stdout
    assert result["module_review"]["review_id"].encode() not in denied.stdout


@native
@require_editor
@pytest.mark.parametrize("name,state", [("PartnerProbe", "layer_conflict"), ("WorkbenchProbe", "layer_changed")])
def test_only_one_side_changes_layer(tmp_path, project, request, monkeypatch, name, state):
    from rentgen_core.errors import CoreError
    pair = editor_history(tmp_path, project, request, monkeypatch, upstream_name=name)
    original = "addon/" + pair.fixture.UPDATE_PATH
    selected = dict(follow_plan_module=original, expect_plan_id=pair.page["plan"]["plan_id"],
                    current_module_layer="base")
    result = pair.runtime.snapshot_git_base(pair.ctx, **pair.params, **selected)
    assert result["git_base"] == pair.page
    review = result["module_review"]
    assert review["state"] == state and review["write_allowed"] is False
    assert review["target_layers"] == dict(current="base", upstream=None)
    assert review["locations"] == dict(base=original, current="base/" + pair.fixture.UPDATE_PATH,
                                     upstream=original.replace("WorkbenchProbe", name))
    assert review["objects_match"] and review["owners_match"] and not review["layers_match"]
    assert review["current"]["identity"]["sha256"] != review["upstream"]["identity"]["sha256"]
    with pytest.raises(CoreError) as error:
        pair.runtime.snapshot_git_base(pair.ctx, **pair.params, **selected, upstream_module_layer="base")
    assert error.value.code == "GIT_LAYER_TARGET_UNAVAILABLE"
