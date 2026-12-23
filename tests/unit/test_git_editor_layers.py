"""Run the installed editor's three-layer history through Core on POSIX."""
import importlib.util
import os
from pathlib import Path
import subprocess
import sys
from types import SimpleNamespace
from uuid import uuid4

import pytest

from rentgen_core import _sqlite, capabilities, resolver
from rentgen_core.local import LocalRuntime
from rentgen_core.registry import ProjectRegistry
from rentgen_core.source_configuration import SourceLayerSpec
import test_linux_capture as capture
from test_linux_capture import scanner
from test_posix_generation import PROJECT, project
from test_retained_git_base import sha
from test_semantic_core import native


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


@native
@pytest.mark.skipif(not os.getenv("RENTGEN_TEST_EDITOR_GIT") or
    (sys.platform == "darwin" and not os.getenv("RENTGEN_TEST_POSIX_SCANNER")),
    reason="Requires editor_git and the matching scanner")
def test_earlier_name_and_unchanged_modules_in_two_extensions(tmp_path, project, request, monkeypatch):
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
    plan = page["plan"]
    assert plan["total_paths"] == 17
    assert plan["counts"] == dict(unchanged=7, same_change=9, take_upstream=1, keep_current=0, conflict=0)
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
    assert runtime.snapshot_git_base(ctx, **pins)["git_base"] == page
