"""Read all three authorized snapshots against Git. No live project or database."""
from dataclasses import asdict
import json
import os
from pathlib import Path
import shutil
import subprocess
from uuid import uuid4

import pytest

from project_access_test_support import revoke_membership
from rentgen_core import git_snapshot_evidence
from rentgen_core.snapshots import SnapshotLayer
from rentgen_core.three_way import plan_three_way
from test_posix_snapshot_session import MODULE, make_generation
from test_retained_git_base import arguments, build_pair, check, denied, sha
from test_semantic_core import native, private_launcher


def triple(tmp_path, monkeypatch, make_generation, algorithm="sha1", *, extra=None,
           executable=(), local=None, source_format="unknown", incoming=None):
    """Keep HEAD at upstream. The current commit is a sibling, never checked out."""
    pair = build_pair(tmp_path, monkeypatch, make_generation, algorithm, extra,
                      source_format=source_format, incoming=incoming)
    first = pair.first
    current = make_generation(extra=local if local is not None else
                              {"data.xml": b"<local/>", "Added/Client.xml": b"local"}, source_format=source_format)
    if current.snapshot == first.snapshot:
        current = first
    elif current.snapshot == pair.second.snapshot:
        current = pair.second
    else:
        shutil.copytree(current.path, first.root / current.catalog.generation_relpath)
    with first.state.transaction(first.owner, write=True) as tx:
        layers = (SnapshotLayer("base", 0, "base", None, "unresolved", source_format),)
        for selected in [current, pair.second]:
            tx.commit_publication(expected_head=tx.get_project_head(), catalog=selected.catalog,
                                  layers=layers, operation_id=str(uuid4()))
    pair.git("read-tree", "--empty")
    # Populate the synthetic index with exact UTF-8 names even on a
    # case-insensitive disk. A checkout can silently lose ONE/B vs One/A.
    rows = bytearray()
    blobs = {}
    for name, data in current.contents.items():
        if data not in blobs:
            blobs[data] = subprocess.run(
                [pair.params["git_executable"], "-C", pair.root, "hash-object", "-w", "--stdin"],
                input=data, capture_output=True, check=True, timeout=20).stdout.strip().decode("ascii")
        mode = "100755" if name in executable else "100644"
        rows.extend(f"{mode} {blobs[data]}\t{name}\0".encode())
    subprocess.run([pair.params["git_executable"], "-C", pair.root, "update-index", "-z", "--index-info"],
                   input=rows, check=True, capture_output=True, timeout=20)
    commit = pair.git("commit-tree", pair.git("write-tree"), "-p", pair.base, "-m", "my work")
    assert set(pair.git("ls-tree", "-rz", "--name-only", commit).rstrip("\0").split("\0")) == set(current.contents)
    (pair.root / MODULE).write_bytes(b"// unrelated dirty working copy\n")
    pair.current = current
    pair.selected = dict(current_snapshot=current.snapshot.snapshot_id, current_commit=commit)
    return pair


def read(pair, **kwargs):
    return check(pair, **(pair.selected | kwargs))


def stable_hash(data):
    return sha(json.dumps(data, ensure_ascii=False, separators=(",", ":"), sort_keys=True).encode())


@native
@pytest.mark.parametrize("algorithm", ["sha1", "sha256"])
def test_retained_plan_splits_independent_edits_adds_and_deletes(tmp_path, monkeypatch, make_generation, algorithm):
    pair = triple(tmp_path, monkeypatch, make_generation, algorithm, extra={"Удалить.xml": b"bye"})
    protected = [pair.root / name for name in (MODULE, ".git/index", ".git/HEAD", ".git/refs/heads/main")]
    before = [p.read_bytes() for p in protected]
    report = read(pair)
    assert report == read(pair)
    assert report["scope"] == "retained-git-plan-v3" and report["schema"] == 3
    assert report["tracked_files_verified"] is True
    for flag in ("vendor_verified", "write_allowed", "live_verified", "full_tree_verified",
                 "capture_origin_verified"):
        assert report[flag] is False
    assert report["merge_base"] == pair.base
    assert report["current"]["snapshot"] == asdict(pair.current.snapshot)
    assert report["current"]["commit"] == pair.selected["current_commit"]
    assert report["head"]["snapshot"] == asdict(pair.second.snapshot)
    assert report["evidence_id"] == stable_hash({k: v for k, v in report.items() if k != "evidence_id"})
    plan = report["plan"]
    reference = plan_three_way(pair.first.contents, pair.current.contents, pair.second.contents)
    assert plan["status"] == "review" and plan["next_cursor"] is None
    assert plan["total_paths"] == 5 and plan["changed_paths"] == 4
    assert plan["counts"] == reference["counts"]
    rows = {row["path"]: row for row in plan["items"]}
    assert list(rows) == sorted(rows)
    assert rows["Удалить.xml"]["current"] is None and rows["Added/Client.xml"]["base"] is None
    assert rows[MODULE]["action"] == "take_upstream" and rows["data.xml"]["action"] == "keep_current"
    for old in reference["changes"]:
        if old["action"] == "unchanged":
            assert old["path"] not in rows
            continue
        row = rows[old["path"]]
        assert row["action"] == old["action"]
        for side in ("base", "current", "upstream"):
            digest = old[side + "_sha256"]
            expected = None if digest is None else {"sha256": digest, "size_bytes": old[side + "_size_bytes"],
                                                    "mode": "100644"}
            assert row[side] == expected
    wire = subprocess.run(arguments(pair, private_launcher(tmp_path), **pair.selected),
                          cwd=tmp_path, check=True, capture_output=True, timeout=45).stdout
    assert json.loads(wire)["result"]["git_base"] == report
    assert b"// unrelated" not in wire and b"<local/>" not in wire
    assert [p.read_bytes() for p in protected] == before


@native
def test_retained_plan_never_drops_executable_bits_or_disguises_conflicts(tmp_path, monkeypatch, make_generation):
    pair = triple(tmp_path, monkeypatch, make_generation, executable=[MODULE, "data.xml"], local={})
    plan = read(pair)["plan"]
    assert plan["counts"]["conflict"] == 1 and plan["status"] == "conflict"
    modified, mode_only = plan["items"]
    assert modified["action"] == "conflict" and modified["current"]["mode"] == "100755"
    assert modified["base"]["sha256"] == modified["current"]["sha256"] != modified["upstream"]["sha256"]
    assert mode_only["action"] == "keep_current" and mode_only["current"]["mode"] == "100755"
    assert "candidate" not in plan


@native
def test_retained_plan_pages_are_bound_to_the_entire_input(tmp_path, monkeypatch, make_generation):
    extra = {f"Templates/{i:03}.xml": b"x" for i in range(141)}
    pair = triple(tmp_path, monkeypatch, make_generation, extra=extra)
    first = read(pair)["plan"]
    second = read(pair, plan_cursor=first["next_cursor"])["plan"]
    assert first["plan_id"] == second["plan_id"] and first["counts"] == second["counts"]
    paths = [r["path"] for page in (first, second) for r in page["items"]]
    assert paths == sorted({MODULE, "Added/Client.xml", "data.xml", *extra})
    assert first["changed_paths"] == len(paths) and second["next_cursor"] is None
    for bad in ("", "x", "a"*64+":128", first["next_cursor"] + "0"):
        denied("GIT_PLAN_CURSOR_INVALID", pair, **pair.selected, plan_cursor=bad)


@native
def test_no_partial_selection_falls_back_and_commits_have_fixed_roles(tmp_path, monkeypatch, make_generation):
    pair = triple(tmp_path, monkeypatch, make_generation)
    assert check(pair)["schema"] == 1
    for params in ({"current_snapshot": pair.selected["current_snapshot"]},
                   {"current_commit": pair.selected["current_commit"]}, {"plan_cursor": "x"},
                   {**pair.selected, "draft_id": str(uuid4())}):
        denied("GIT_BASE_INVALID", pair, **params)
    for bad in (pair.base, pair.tip, "HEAD", pair.selected["current_commit"][:20]):
        denied("GIT_BASE_INVALID", pair, **dict(pair.selected, current_commit=bad))
    denied("GIT_TREE_MISMATCH", pair, **dict(pair.selected, current_snapshot=pair.params["base_snapshot"]))
    wrong_parent = pair.git("commit-tree", pair.git("write-tree"), "-p", pair.tip, "-m", "not siblings")
    denied("GIT_MERGE_BASE_MISMATCH", pair, **dict(pair.selected, current_commit=wrong_parent))
    extra = pair.root / "outside.xml"
    extra.write_bytes(b"outside")
    pair.git("add", "--", extra.name)
    untracked_peer = pair.git("commit-tree", pair.git("write-tree"), "-p", pair.base, "-m", "outside")
    denied("GIT_TREE_MISMATCH", pair, **dict(pair.selected, current_commit=untracked_peer))


@native
def test_retained_plan_rechecks_access_after_last_listing(tmp_path, monkeypatch, make_generation):
    pair = triple(tmp_path, monkeypatch, make_generation)
    listings, original = [], git_snapshot_evidence._git

    def revoke(root, args, *other):
        value = original(root, args, *other)
        if args[0] == "ls-tree":
            listings.append(args[-1])
            if len(listings) == 3:
                with pair.first.state.transaction(pair.first.owner, write=True) as tx:
                    revoke_membership(tx, pair.first.principal)
        return value

    monkeypatch.setattr(git_snapshot_evidence, "_git", revoke)
    denied("PROJECT_FORBIDDEN", pair, **pair.selected)
    assert len(set(listings)) == 3


@native
@pytest.mark.parametrize("a,b", [("One/A.xml", "ONE/B.xml"), ("ß.xml", "SS.xml"),
                                  ("File", "file/b.txt")])
def test_retained_plan_refuses_portable_path_aliases_across_snapshots(
        tmp_path, monkeypatch, make_generation, a, b):
    pair = triple(tmp_path, monkeypatch, make_generation, extra={a: b"before"}, local={b: b"mine"})
    denied("GIT_PLAN_PATH_COLLISION", pair, **pair.selected)


@native
@pytest.mark.skipif(not os.environ.get("RENTGEN_TEST_WORKBENCH_WASM"), reason="Requires the built editor runtime")
def test_cli_and_editor_agree_on_every_page_even_when_the_conflict_is_last(tmp_path, monkeypatch, make_generation):
    extra = {f"Before/{i:03}.xml": b"x" for i in range(135)}
    local = {MODULE: b"Procedure Caller() Export\n// local\nCallee.Target();\nEndProcedure\n"}
    pair = triple(tmp_path, monkeypatch, make_generation, extra=extra, local=local)
    launcher = private_launcher(tmp_path)
    wasm = Path(os.environ["RENTGEN_TEST_WORKBENCH_WASM"]).resolve(strict=True)
    shutil.copyfile(wasm, tmp_path / "workbench.wasm")
    request = dict(selection=dict(
        project_id=pair.ctx.project_id, head=asdict(pair.runtime.head(pair.ctx.principal, pair.ctx.project_id)),
        **{k:pair.params[k] for k in ("base_snapshot", "snapshot", "git_sha256", "base_commit", "tip_commit")}),
        **pair.selected)
    bridge = """
const fs = require('node:fs');
const {loadIndex} = require('./integrations/vscode-rentgen/lib/rust-index.cjs');
const [dir, hash] = process.argv.slice(1);
loadIndex(dir, hash).then(runtime=>{
  const {request,report} = JSON.parse(fs.readFileSync(0,'utf8'));
  process.stdout.write(JSON.stringify(runtime.correlateGitFiles(request,report)));
}).catch(e=>{ console.error(e.message); process.exitCode=1; });
"""
    views = []
    for index in range(2):
        options = {} if not index else dict(plan_cursor=views[-1]["next_cursor"])
        command = arguments(pair, launcher, **pair.selected, **options)
        result = subprocess.run(command, cwd=tmp_path, check=True, capture_output=True, timeout=60)
        report = json.loads(result.stdout)["result"]["git_base"]
        assert report["plan"]["status"] == "conflict"
        if index:
            request["cursor"] = options["plan_cursor"]
        node = subprocess.run(["node", "-e", bridge, tmp_path, sha(wasm.read_bytes())],
            cwd=Path(__file__).resolve().parents[2], timeout=45, check=True, capture_output=True,
            input=json.dumps({"request":request, "report":report}).encode())
        view = json.loads(node.stdout)
        assert view["scope"] == "git-plan-selection-v3"
        assert view["write_allowed"] is False and view["evidence_id"] == report["evidence_id"]
        assert "Конфликтов 1" in view["title"]
        assert view["plan_id"] == report["plan"]["plan_id"]
        assert view["next_cursor"] == report["plan"]["next_cursor"]
        views.append(view)
    assert views[0]["plan_id"] == views[1]["plan_id"]
    assert len(views[0]["items"]) == 128 and len(views[1]["items"]) == 8
    assert views[1]["next_cursor"] is None and views[1]["items"][-1]["label"] == MODULE
    assert views[1]["items"][-1]["description"] == "Конфликт"
