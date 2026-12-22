"""Pinned local Git commits and two real retained catalogs. No external service."""
from dataclasses import asdict
import hashlib
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import time
from types import SimpleNamespace
from uuid import uuid4

import pytest

from project_access_test_support import grant_membership, revoke_membership
from rentgen_core import capabilities, git_snapshot_evidence
from rentgen_core.errors import CoreError
from rentgen_core.snapshots import SnapshotLayer
from test_posix_snapshot_session import MODULE, PROJECT, make_generation
from test_semantic_core import native, owned_installation, private_launcher

COMMAND = "snapshot-git-base"


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def test_snapshot_git_base_is_a_separate_read_contract(monkeypatch):
    assert capabilities.COMMAND_CAPABILITIES[COMMAND] == "snapshot.git.base"
    for platform, supported in [("linux", True), ("win32", True), ("darwin", False)]:
        monkeypatch.setattr(capabilities, "_platform", platform)
        assert capabilities.operation_supported(COMMAND) is supported


def build_pair(tmp_path, monkeypatch, make_generation, algorithm="sha1", extra=None):
    extra = extra or {}
    git = Path(shutil.which("git")).resolve(strict=True)
    # Keep test hooks, credential settings and user identities out of the generated histories.
    for key in tuple(os.environ):
        if key.upper().startswith("GIT_"):
            monkeypatch.delenv(key)
    monkeypatch.setenv("GIT_CONFIG_NOSYSTEM", "1")
    monkeypatch.setenv("GIT_CONFIG_GLOBAL", os.devnull)
    first, runtime, config = owned_installation(tmp_path, monkeypatch, make_generation, extra)
    new = first.contents[MODULE].replace(b"Callee.Target();", b"// change\nCallee.Target();")
    second = make_generation(extra={**extra, MODULE: new})
    shutil.copytree(second.path, first.root / second.catalog.generation_relpath)
    with first.state.transaction(first.owner, write=True) as tx:
        grant_membership(tx, first.principal, {"project:read", "analysis:run"})
        tx.commit_publication(expected_head=tx.get_project_head(), catalog=second.catalog,
            layers=(SnapshotLayer("base", 0, "base", None, "unresolved", "unknown"),),
            operation_id=str(uuid4()))
    ctx = runtime.state_context(first.principal, PROJECT)
    root = ctx.source_root
    root.mkdir(mode=0o700)
    assert root.resolve() == root

    def invoke(*args):
        return subprocess.run([git, "-C", root, *args], check=True, capture_output=True, timeout=20).stdout.decode().strip()

    invoke("init", "--initial-branch=main", "--object-format="+algorithm)
    invoke("config", "user.name", "Owned history")
    invoke("config", "user.email", "local@example.invalid")
    invoke("config", "core.autocrlf", "false")

    def commit(g, title):
        for name, raw in g.contents.items():
            file = root / name
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(raw)
        invoke("add", ".")
        invoke("commit", "-m", title)
        return invoke("rev-parse", "HEAD")

    base = commit(first, "original")
    tip = commit(second, "incoming")
    lib, digest, _ = config
    params = dict(base_snapshot=first.snapshot.snapshot_id, snapshot=second.snapshot.snapshot_id,
                  base_commit=base, tip_commit=tip, repository=root, git_executable=git,
                  git_sha256=sha(git.read_bytes()), semantic_module=lib, semantic_sha256=digest)
    return SimpleNamespace(first=first, second=second, runtime=runtime, ctx=ctx, root=root,
                           git=invoke, params=params, base=base, tip=tip)


def check(pair, **changes):
    return pair.runtime.snapshot_git_base(pair.ctx, **(pair.params | changes))["git_base"]


def denied(code, pair, **changes):
    with pytest.raises(CoreError) as error:
        check(pair, **changes)
    assert error.value.code == code


def arguments(pair, launcher, **changes):
    command = [sys.executable, "-I", "-B", "-X", "utf8", launcher, COMMAND,
               "--registry", pair.runtime.registry_path, "--project", PROJECT]
    for key, value in (pair.params | changes).items():
        command.extend(("--"+key.replace("_", "-"), value))
    return command


@native
@pytest.mark.parametrize("algorithm", ["sha1", "sha256"])
def test_replays_canonical_base_from_retained_files_and_pinned_git(tmp_path, monkeypatch, make_generation, algorithm):
    pair = build_pair(tmp_path, monkeypatch, make_generation, algorithm, {"Модули/Пустой.bsl": b""})
    changed = pair.root / MODULE
    changed.write_bytes(b"// unsaved work outside both retained inputs\n")
    original_index = sha((pair.root / ".git/index").read_bytes())
    result = check(pair)
    assert result["scope"] == "retained-git-base-v1"
    assert result["schema"] == 1 and result["project_id"] == PROJECT
    assert result["git_ancestry_verified"] is True
    assert all(result[flag] is False for flag in ("write_allowed", "live_verified", "vendor_verified", "capture_origin_verified"))
    assert result["merge_base"] == pair.base
    assert result["git_sha256"] == pair.params["git_sha256"]
    assert result["head"] == asdict(pair.runtime.head(pair.first.principal, PROJECT))
    for key, repo, commit in (("base", pair.first, pair.base), ("upstream", pair.second, pair.tip)):
        row = result[key]
        assert row["snapshot"] == asdict(repo.snapshot)
        assert row["commit"] == commit and row["tree"] == pair.git("rev-parse", commit+"^{tree}")
        assert row["object_format"] == algorithm and row["source_digest"] == repo.catalog.source_digest
        assert row["files"] == len(repo.contents) and row["tree_entries_outside_snapshot"] == 0
    serialized = json.dumps(result, ensure_ascii=False)
    assert not any(secret in serialized for secret in (str(pair.root), str(tmp_path), MODULE, "Callee", "Модули"))
    body = result.copy()
    assert body.pop("evidence_id") == sha(json.dumps(body, sort_keys=True, separators=(",", ":")).encode("utf-8"))
    assert check(pair) == result
    launcher = private_launcher(tmp_path)
    argv = arguments(pair, launcher)
    proc = subprocess.run(argv, cwd=tmp_path, capture_output=True, timeout=60)
    assert proc.returncode == 0 and not proc.stderr, proc.stdout[:250]
    assert json.loads(proc.stdout)["result"] == {"git_base": result}
    assert original_index == sha((pair.root / ".git/index").read_bytes())
    assert changed.read_bytes() == b"// unsaved work outside both retained inputs\n"
    assert pair.git("rev-parse", "HEAD") == pair.tip


@native
def test_git_binding_refuses_wrong_graph_edges_and_short_or_moving_names(tmp_path, monkeypatch, make_generation):
    pair = build_pair(tmp_path, monkeypatch, make_generation)
    for commit in ("HEAD", pair.base[:24], "g"*40, "0"*64, pair.tip, "--all"):
        denied("GIT_BASE_INVALID", pair, base_commit=commit)
    denied("HEAD_CONFLICT", pair, snapshot=pair.params["base_snapshot"], base_snapshot=pair.params["snapshot"])
    denied("GIT_SNAPSHOT_CONTEXT", pair, repository=tmp_path)
    denied("GIT_EXECUTABLE_MISMATCH", pair, git_sha256="0"*64)
    denied("SEMANTIC_MODULE_UNAVAILABLE", pair, semantic_sha256="0"*64)
    pair.git("tag", "-a", "-m", "tag", "original", pair.base)
    denied("GIT_BASE_INVALID", pair, base_commit=pair.git("rev-parse", "refs/tags/original"))
    sibling = pair.git("commit-tree", pair.base+"^{tree}", "-p", pair.base, "-m", "same bytes, other branch")
    denied("GIT_HISTORY_REWRITE", pair, base_commit=sibling)
    pair.git("replace", "--graft", pair.tip, sibling)
    denied("GIT_HISTORY_REWRITE", pair, base_commit=sibling)
    assert check(pair)["merge_base"] == pair.base
    for name in ("info/grafts", "shallow"):
        marker = pair.root / ".git" / name
        marker.write_text(pair.tip+"\n", encoding="ascii")
        denied("GIT_BASE_HISTORY_UNAVAILABLE", pair)
        marker.unlink()
    pair.git("commit", "--allow-empty", "-m", "head moved")
    denied("GIT_HEAD_CHANGED", pair)


@native
def test_every_retained_file_and_final_grant_are_mandatory(tmp_path, monkeypatch, make_generation):
    pair = build_pair(tmp_path, monkeypatch, make_generation)
    (pair.root / "data.xml").write_bytes(b"<other/>")
    pair.git("add", "data.xml")
    pair.git("commit", "-m", "unrelated descriptor differs")
    denied("GIT_TREE_MISMATCH", pair, tip_commit=pair.git("rev-parse", "HEAD"))
    pair.git("restore", "--source="+pair.tip, "data.xml")
    (pair.root / "outside.txt").write_bytes(b"outside retained set")
    pair.git("add", ".")
    pair.git("commit", "-m", "track more than the capture")
    tip = pair.git("rev-parse", "HEAD")
    result = check(pair, tip_commit=tip)
    assert result["upstream"]["tree_entries_outside_snapshot"] == 1
    assert result["full_tree_verified"] is False
    original = git_snapshot_evidence._git
    revoked = False

    def revoke(*args, **kwargs):
        nonlocal revoked
        raw = original(*args, **kwargs)
        if args[1][0] == "ls-tree" and not revoked:
            with pair.first.state.transaction(pair.first.owner, write=True) as tx:
                revoke_membership(tx, pair.first.principal)
            revoked = True
        return raw

    monkeypatch.setattr(git_snapshot_evidence, "_git", revoke)
    denied("PROJECT_FORBIDDEN", pair, tip_commit=tip)
    assert revoked
    monkeypatch.setattr(git_snapshot_evidence, "_git", lambda *a: pytest.fail("Denied read launched Git"))
    denied("PROJECT_FORBIDDEN", pair, tip_commit=tip)


@native
@pytest.mark.parametrize("damage", ["extra", "truncated", "unexpected_tree"])
def test_rev_parse_rejects_malformed_group_before_reading_either_tree(tmp_path, monkeypatch, make_generation, damage):
    pair = build_pair(tmp_path, monkeypatch, make_generation)
    original = git_snapshot_evidence._git
    calls = []

    def corrupt(root, args, *rest):
        calls.append(args[0])
        output = original(root, args, *rest)
        if args[0] != "rev-parse":
            pytest.fail("Unverified group reached " + args[0])
        lines = output.splitlines()
        assert len(lines) == 6
        if damage == "unexpected_tree":
            lines[-1] = b"?" * 40
        elif damage == "extra":
            lines.append(b"extra")
        else:
            lines.pop()
        return b"\n".join(lines) + b"\n"

    monkeypatch.setattr(git_snapshot_evidence, "_git", corrupt)
    denied("GIT_BASE_INVALID" if damage == "unexpected_tree" else "GIT_TREE_PROBE_FAILED", pair)
    assert calls == ["rev-parse"]


@native
def test_git_and_catalog_heads_are_rechecked_after_the_second_tree(tmp_path, monkeypatch, make_generation):
    pair = build_pair(tmp_path, monkeypatch, make_generation)
    original = git_snapshot_evidence._git
    calls = []

    def advance(*args, **kwargs):
        data = original(*args, **kwargs)
        calls.append(args[1][0])
        if args[1][0] == "ls-tree" and calls.count("ls-tree") == 2:
            pair.git("commit", "--allow-empty", "-m", "changed during verification")
        return data

    monkeypatch.setattr(git_snapshot_evidence, "_git", advance)
    denied("GIT_HEAD_CHANGED", pair)
    assert calls == ["rev-parse", "ls-tree", "ls-tree", "rev-parse"]


@native
@pytest.mark.skipif(not os.environ.get("RENTGEN_GIT_BASE_CONTROL"), reason="Optional two-build CLI benchmark")
def test_pair_two_git_base_builds(tmp_path, monkeypatch, make_generation):
    """The control must be another trusted ABI 1 build with the same Git command contract."""
    extra = {f"Templates/T{i:04}.xml": b"<text>"+b"x"*8192+b"</text>" for i in range(1021)}
    pair = build_pair(tmp_path, monkeypatch, make_generation, extra=extra)
    launcher = private_launcher(tmp_path)
    before = Path(os.environ["RENTGEN_GIT_BASE_CONTROL"]).resolve(strict=True)
    previous = {"semantic_module": before, "semantic_sha256": sha(before.read_bytes())}
    assert previous["semantic_sha256"] != pair.params["semantic_sha256"]
    options = {"before": previous, "after": {}}
    measurements = []
    expected = None
    for trial in range(6):
        for name in (("after", "before") if trial % 2 else ("before", "after")):
            timer = ["-l"] if sys.platform == "darwin" else ["-f", "rss_kib=%M"]
            command = ["/usr/bin/time", *timer, *arguments(pair, launcher, **options[name])]
            start = time.perf_counter_ns()
            run = subprocess.run(command, check=True, capture_output=True, cwd=tmp_path, timeout=240)
            elapsed = time.perf_counter_ns() - start
            row = json.loads(run.stdout)["result"]["git_base"]
            if expected is None:
                expected = row
            assert row == expected and row["base"]["files"] == row["upstream"]["files"] == 1024
            lines = run.stderr.decode("ascii").splitlines()
            if sys.platform == "darwin":
                peak, = [int(s.split()[0]) for s in lines if "maximum resident set size" in s]
            else:
                peak, = [1024*int(s.split("=")[1]) for s in lines if s.startswith("rss_kib=")]
            assert elapsed > 0 and peak > 0
            measurements.append(dict(trial=trial, name=name, ns=elapsed, rss_bytes=peak))
    result = dict(control=previous["semantic_sha256"], current=pair.params["semantic_sha256"],
                  git=pair.params["git_sha256"], evidence_id=expected["evidence_id"], samples=measurements)
    (tmp_path / "git-base-pairs.json").write_text(json.dumps(result), "utf-8")
    for name in options:
        group = [r for r in measurements if r["name"] == name]
        print(name, statistics.median(r["ns"] for r in group)/1e6,
              statistics.median(r["rss_bytes"] for r in group)/1048576)
