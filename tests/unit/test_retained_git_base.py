"""Pinned local Git commits and two real retained catalogs. No external service."""
from dataclasses import asdict, replace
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
from rentgen_core import capabilities, git_snapshot_evidence, resolver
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


def build_pair(tmp_path, monkeypatch, make_generation, algorithm="sha1", extra=None, *,
               source_format="unknown", incoming=None):
    extra = extra or {}
    monkeypatch.setattr(resolver, "sys", SimpleNamespace(platform="linux"))
    git = Path(shutil.which("git")).resolve(strict=True)
    # Keep test hooks, credential settings and user identities out of the generated histories.
    for key in tuple(os.environ):
        if key.upper().startswith("GIT_"):
            monkeypatch.delenv(key)
    monkeypatch.setenv("GIT_CONFIG_NOSYSTEM", "1")
    monkeypatch.setenv("GIT_CONFIG_GLOBAL", os.devnull)
    first, runtime, config = owned_installation(tmp_path, monkeypatch, make_generation, (source_format, extra))
    new = first.contents[MODULE].replace(b"Callee.Target();", b"// change\nCallee.Target();")
    next_files = {**extra, MODULE: new, **(incoming or {})}
    second = make_generation(extra={k: v for k, v in next_files.items() if v is not None}, source_format=source_format)
    shutil.copytree(second.path, first.root / second.catalog.generation_relpath)
    with first.state.transaction(first.owner, write=True) as tx:
        grant_membership(tx, first.principal, {"project:read", "analysis:run"})
        tx.commit_publication(expected_head=tx.get_project_head(), catalog=second.catalog,
            layers=(SnapshotLayer("base", 0, "base", None, "unresolved", source_format),),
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
        if g is second:
            missing = sorted(set(first.contents) - set(second.contents))
            if missing:
                # Leave old files in this synthetic worktree, remove them only in the tip tree.
                invoke("rm", "--cached", "--", *missing)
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
    from rentgen_core.cli import _snapshot_git_base
    return _snapshot_git_base(pair.runtime, pair.ctx, **(pair.params | changes))["git_base"]


def denied(code, pair, **changes):
    with pytest.raises(CoreError) as error:
        check(pair, **changes)
    assert error.value.code == code


def arguments(pair, launcher, **changes):
    command = [sys.executable, "-I", "-B", "-X", "utf8", launcher, COMMAND,
               "--registry", pair.runtime.registry_path, "--project", PROJECT]
    for key, value in (pair.params | changes).items():
        command.extend(("--"+key.replace("_", "-"), str(value)))
    return command


def draft_side(pair, *, parent=None, content=None, extra=None):
    """Create a local side commit without changing HEAD. Use only this owned test repository."""
    from rentgen_core.draft_editing import _save
    from rentgen_core.sources import SourceRef

    first = pair.first
    candidate = content or first.contents[MODULE].replace(b"Callee.Target();", b"// local\nCallee.Target();")
    ref = SourceRef(first.snapshot, "base", MODULE, sha(first.contents[MODULE]))
    runtime = replace(pair.runtime, graph_reader_factory=first.options["graph_reader_factory"])
    ctx = runtime.resolve(first.owner, PROJECT, first.snapshot.snapshot_id)
    receipt = _save(ctx, ref, candidate, draft_id=str(uuid4()), title="Local saved revision",
                    expected_revision=0, operation_id=str(uuid4()))
    (pair.root / MODULE).write_bytes(candidate)
    for name, data in (extra or {}).items():
        (pair.root / name).write_bytes(data)
    pair.git("add", ".")
    tree = pair.git("write-tree")
    commit = pair.git("commit-tree", tree, "-p", parent or pair.base, "-m", "saved revision")
    # The working copy stays dirty. Its bytes are deliberately unrelated to the proposal.
    (pair.root / MODULE).write_bytes(b"// not the draft\n")
    return dict(draft_commit=commit, draft_id=receipt["draft_id"], revision=receipt["revision"]), receipt, candidate


@native
@pytest.mark.parametrize("algorithm", ["sha1", "sha256"])
def test_saved_git_side_replays_all_tracked_leaves_without_reading_worktree(
        tmp_path, monkeypatch, make_generation, algorithm):
    pair = build_pair(tmp_path, monkeypatch, make_generation, algorithm)
    side, receipt, raw = draft_side(pair)
    original_index = sha((pair.root / ".git/index").read_bytes())
    row = check(pair, **side)
    assert row["schema"] == 2 and row["scope"] == "retained-git-merge-base-v2"
    assert row["merge_base"] == pair.base and row["git_ancestry_verified"] is True
    assert row["tracked_files_verified"] is True
    assert all(row[k] is False for k in ("capture_origin_verified", "full_tree_verified", "live_verified",
                                       "write_allowed", "vendor_verified"))
    assert row["current"] == dict(
        commit=side["draft_commit"], tree=pair.git("rev-parse", side["draft_commit"]+"^{tree}"),
        files=len(pair.first.contents), object_format=algorithm, proposal_content_id=receipt["proposal_content_id"],
        draft=dict(draft_id=side["draft_id"], revision=1, operation_id=receipt["operation_id"], sha256=sha(raw)),
        source_ref_sha256=sha(json.dumps(receipt["source_ref"], sort_keys=True,
                                         ensure_ascii=False, separators=(",", ":")).encode()))
    assert MODULE not in json.dumps(row)
    body = row.copy()
    assert body.pop("evidence_id") == sha(json.dumps(body, sort_keys=True, separators=(",", ":")).encode())
    proc = subprocess.run(arguments(pair, private_launcher(tmp_path), **side), cwd=tmp_path, capture_output=True, timeout=60)
    assert proc.returncode == 0 and not proc.stderr, proc.stdout[:250]
    assert json.loads(proc.stdout)["result"] == {"git_base": row}
    assert pair.git("rev-parse", "HEAD") == pair.tip
    assert sha((pair.root / ".git/index").read_bytes()) == original_index
    assert (pair.root / MODULE).read_bytes() == b"// not the draft\n"
    assert check(pair)["schema"] == 1


@native
def test_partial_selection_or_a_different_draft_must_not_fall_back_to_two_sides(
        tmp_path, monkeypatch, make_generation):
    pair = build_pair(tmp_path, monkeypatch, make_generation)
    side, _, _ = draft_side(pair)
    for key in side:
        denied("GIT_BASE_INVALID", pair, **{k: v for k, v in side.items() if k != key})
    for bad in [True, -1, 0, 2**53]:
        denied("GIT_BASE_INVALID", pair, **dict(side, revision=bad))
    for bad in [pair.base, pair.tip, "HEAD", "a"*64, side["draft_commit"][:24]]:
        denied("GIT_BASE_INVALID", pair, **dict(side, draft_commit=bad))
    denied("DRAFT_NOT_FOUND", pair, **dict(side, revision=2))
    other, _, _ = draft_side(pair, content=b"// other saved version\n")
    denied("GIT_TREE_MISMATCH", pair, **dict(side, draft_id=other["draft_id"]))
    pair.git("tag", "-a", "-m", "not a commit", "tagged", side["draft_commit"])
    denied("GIT_BASE_INVALID", pair, **dict(side, draft_commit=pair.git("rev-parse", "refs/tags/tagged")))


@native
def test_identical_bytes_saved_twice_have_distinct_git_evidence_and_a_stable_history(
        tmp_path, monkeypatch, make_generation):
    from rentgen_core.draft_editing import _save
    from rentgen_core.sources import SourceRef

    pair = build_pair(tmp_path, monkeypatch, make_generation)
    side, first, raw = draft_side(pair)
    before = check(pair, **side)
    base = pair.first
    runtime = replace(pair.runtime, graph_reader_factory=base.options["graph_reader_factory"])
    ctx = runtime.resolve(base.owner, PROJECT, base.snapshot.snapshot_id)
    ref = SourceRef(base.snapshot, "base", MODULE, sha(base.contents[MODULE]))
    second = _save(ctx, ref, raw, draft_id=side["draft_id"], title="Save again",
                   expected_revision=1, operation_id=str(uuid4()))
    assert second["proposal_content_id"] == first["proposal_content_id"]
    assert second["revision"] == 2 and second["operation_id"] != first["operation_id"]
    after = check(pair, **dict(side, revision=2))
    assert before["current"]["tree"] == after["current"]["tree"]
    assert before["current"]["draft"]["sha256"] == after["current"]["draft"]["sha256"]
    assert after["current"]["draft"]["operation_id"] == second["operation_id"]
    assert before["evidence_id"] != after["evidence_id"]
    assert check(pair, **side) == before


@native
def test_legacy_extension_cannot_silently_answer_a_new_selection(tmp_path, monkeypatch, make_generation):
    from rentgen_core import local
    pair = build_pair(tmp_path, monkeypatch, make_generation)
    side, _, _ = draft_side(pair)
    result = check(pair)
    module = local._semantic_module(pair.params["semantic_module"], pair.params["semantic_sha256"])
    calls = []

    def original(project, inputs, policy, initial, authorize, opened):
        calls.append(project)
        return module.git_base(project, inputs, policy, initial, authorize, opened)

    monkeypatch.setattr(local, "_semantic_module", lambda *a: SimpleNamespace(git_base=original))
    assert check(pair) == result
    denied("SEMANTIC_MODULE_UNAVAILABLE", pair, **side)
    assert calls == [PROJECT]


@native
def test_current_side_must_preserve_all_other_leaf_ids_modes_and_paths(tmp_path, monkeypatch, make_generation):
    pair = build_pair(tmp_path, monkeypatch, make_generation)
    side, _, _ = draft_side(pair)

    def staged():
        return pair.git("commit-tree", pair.git("write-tree"), "-p", pair.base, "-m", "changed tree")

    pair.git("update-index", "--chmod=+x", MODULE)
    denied("GIT_TREE_MISMATCH", pair, **dict(side, draft_commit=staged()))
    pair.git("update-index", "--chmod=-x", MODULE)
    pair.git("update-index", "--force-remove", "data.xml")
    denied("GIT_TREE_MISMATCH", pair, **dict(side, draft_commit=staged()))
    for extras in [{"data.xml": b"<changed/>"}, {"unrelated.txt": b"not in the retained catalog"}]:
        changed, _, _ = draft_side(pair, extra=extras)
        denied("GIT_TREE_MISMATCH", pair, **changed)
        for name in extras:
            if name in pair.first.contents:
                (pair.root / name).write_bytes(pair.first.contents[name])
    # An extra upstream entry was allowed in the two-commit profile. It
    # invalidates coverage of all tracked paths in the three-commit profile.
    (pair.root / MODULE).write_bytes(pair.second.contents[MODULE])
    pair.git("add", ".")
    pair.git("commit", "-m", "upstream also has an extra leaf")
    tip = pair.git("rev-parse", "HEAD")
    assert check(pair, tip_commit=tip)["upstream"]["tree_entries_outside_snapshot"] == 1
    denied("GIT_TREE_MISMATCH", pair, tip_commit=tip, **side)


@native
def test_only_the_unique_best_common_ancestor_qualifies(tmp_path, monkeypatch, make_generation):
    pair = build_pair(tmp_path, monkeypatch, make_generation)
    side, _, _ = draft_side(pair, parent=pair.tip)
    denied("GIT_MERGE_BASE_MISMATCH", pair, **side)
    # Both base and a second unrelated root are best common ancestors.
    other = pair.git("commit-tree", pair.base+"^{tree}", "-m", "other root")
    left = pair.git("commit-tree", side["draft_commit"]+"^{tree}", "-p", pair.base, "-p", other, "-m", "left")
    right = pair.git("commit-tree", pair.tip+"^{tree}", "-p", other, "-p", pair.base, "-m", "right")
    pair.git("update-ref", "HEAD", right, pair.tip)
    assert set(pair.git("merge-base", "--all", left, right).splitlines()) == {pair.base, other}
    assert check(pair, tip_commit=right)["git_ancestry_verified"] is True
    denied("GIT_MERGE_BASE_MISMATCH", pair, tip_commit=right, **dict(side, draft_commit=left))


@native
@pytest.mark.parametrize("change", ["merge-base", "head", "grant", "draft"])
def test_final_checks_cover_both_tips_the_saved_revision_and_access(
        tmp_path, monkeypatch, make_generation, change):
    from rentgen_core import draft_editing

    pair = build_pair(tmp_path, monkeypatch, make_generation)
    side, _, _ = draft_side(pair)
    git = git_snapshot_evidence._git
    read = draft_editing._stored
    calls, reads = [], []

    def observe(*args, **kwargs):
        raw = git(*args, **kwargs)
        calls.append(args[1][0])
        if calls[-1] == "ls-tree" and calls.count("ls-tree") == 3:
            if change == "head":
                pair.git("commit", "--allow-empty", "-m", "moved")
            if change == "grant":
                with pair.first.state.transaction(pair.first.owner, write=True) as tx:
                    revoke_membership(tx, pair.first.principal)
        if change == "merge-base" and calls.count("merge-base") == 2:
            return raw + raw
        return raw

    def selected(*args):
        value, proposal = read(*args)
        reads.append(value["receipt"]["revision"])
        if change == "draft" and len(reads) == 2:
            value["receipt"]["operation_id"] = str(uuid4())
        return value, proposal

    monkeypatch.setattr(git_snapshot_evidence, "_git", observe)
    monkeypatch.setattr(draft_editing, "_stored", selected)
    denied({"head":"GIT_HEAD_CHANGED", "grant":"PROJECT_FORBIDDEN",
            "draft":"GIT_TREE_MISMATCH", "merge-base":"GIT_MERGE_BASE_MISMATCH"}[change], pair, **side)
    assert calls.count("ls-tree") == 3
    assert reads == ([1] if change == "grant" else [1, 1])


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
    compare_chain = os.environ.get("RENTGEN_GIT_BASE_CHAIN") == "1"
    compare_plan = compare_chain or os.environ.get("RENTGEN_GIT_BASE_PLAN") == "1"
    if compare_plan:
        from test_retained_git_plan import triple
        local = b"Procedure Caller() Export\n// local\nCallee.Target();\nEndProcedure\n"
        pair = triple(tmp_path, monkeypatch, make_generation, extra=extra, local={**extra, MODULE: local})
    else:
        pair = build_pair(tmp_path, monkeypatch, make_generation, extra=extra)
    launcher = private_launcher(tmp_path)
    before = Path(os.environ["RENTGEN_GIT_BASE_CONTROL"]).resolve(strict=True)
    previous = {"semantic_module": before, "semantic_sha256": sha(before.read_bytes())}
    assert previous["semantic_sha256"] != pair.params["semantic_sha256"]
    options = {"before": previous, "after": {}}
    if compare_plan:
        side, _, _ = draft_side(pair, content=local)
        assert pair.git("rev-parse", side["draft_commit"]+"^{tree}") == pair.git(
            "rev-parse", pair.selected["current_commit"]+"^{tree}")
        plan = dict(pair.selected, current_commit=side["draft_commit"])
        if compare_chain:
            options = {"before": previous | plan, "after": plan}
        else:
            options = {"before": previous | side, "after": side, "plan": plan}
    elif os.environ.get("RENTGEN_GIT_BASE_THREE") == "1":
        options["three"], _, _ = draft_side(pair)
    measurements = []
    expected = {}
    for trial in range(6):
        names = list(options)
        shift = trial // 2 if len(names) == 3 else 0
        order = names[shift:] + names[:shift]
        for name in order[::-1 if trial % 2 else 1]:
            timer = ["-l"] if sys.platform == "darwin" else ["-f", "rss_kib=%M"]
            command = ["/usr/bin/time", *timer, *arguments(pair, launcher, **options[name])]
            start = time.perf_counter_ns()
            run = subprocess.run(command, check=True, capture_output=True, cwd=tmp_path, timeout=240)
            elapsed = time.perf_counter_ns() - start
            row = json.loads(run.stdout)["result"]["git_base"]
            key = name if name in ("three", "plan") else "control"
            assert row == expected.setdefault(key, row)
            assert row["base"]["files"] == row["upstream"]["files"] == 1024
            if key == "three":
                assert row["tracked_files_verified"] is True and row["current"]["files"] == 1024
                assert row["current"]["commit"] == options[name]["draft_commit"]
            if compare_plan:
                assert row["tracked_files_verified"] is True and row["current"]["files"] == 1024
                assert row["current"]["commit"] == side["draft_commit"]
                if key == "plan" or compare_chain:
                    assert row["plan"]["counts"]["conflict"] == row["plan"]["changed_paths"] == 1
                    assert row["plan"]["items"][0]["path"] == MODULE
                    assert row["plan"]["total_paths"] == 1024 and row["plan"]["next_cursor"] is None
            lines = run.stderr.decode("ascii").splitlines()
            if sys.platform == "darwin":
                peak, = [int(s.split()[0]) for s in lines if "maximum resident set size" in s]
            else:
                peak, = [1024*int(s.split("=")[1]) for s in lines if s.startswith("rss_kib=")]
            assert elapsed > 0 and peak > 0
            measurements.append(dict(trial=trial, name=name, ns=elapsed, rss_bytes=peak))
    result = dict(control=previous["semantic_sha256"], current=pair.params["semantic_sha256"],
                  git=pair.params["git_sha256"], evidence_id=expected["control"]["evidence_id"], samples=measurements)
    if compare_chain:
        result["plan_id"] = expected["control"]["plan"]["plan_id"]
    for key in ("three", "plan"):
        if key not in options:
            continue
        for field in ("base", "upstream", "head", "merge_base", "git_sha256"):
            assert expected[key][field] == expected["control"][field]
        if key == "plan":
            assert expected["plan"]["current"]["tree"] == expected["control"]["current"]["tree"]
            result["plan_evidence_id"] = expected["plan"]["evidence_id"]
        else:
            result["merge_evidence_id"] = expected["three"]["evidence_id"]
    (tmp_path / "git-base-pairs.json").write_text(json.dumps(result), "utf-8")
    for name in options:
        group = [r for r in measurements if r["name"] == name]
        print(name, statistics.median(r["ns"] for r in group)/1e6,
              statistics.median(r["rss_bytes"] for r in group)/1048576)
