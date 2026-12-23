"""Optional process measurements. Use two reviewed checkouts and disposable fixtures."""
import base64
from dataclasses import asdict, replace
from hashlib import sha256
import json
import os
from pathlib import Path
import statistics
import sys
from uuid import uuid4

import pytest

from project_access_test_support import grant_membership
from rentgen_core import draft_editing
from rentgen_core.sources import SourceRef
from test_git_module_review_cost import measure
from test_posix_snapshot_session import make_generation, MODULE, PROJECT
from test_retained_git_base import draft_side
from test_retained_git_plan import read, stable_hash, triple
from test_semantic_core import native, owned_installation, private_launcher


def extra():
    return {f"Templates/T{i:04}.xml": b"<text>" + b"x" * 8192 + b"</text>" for i in range(1021)}


@native
@pytest.mark.skipif(os.getenv("RENTGEN_CHECKPOINT_STRESS") != "1", reason="Large retained draft with explicit host policy")
def test_large_draft_under_repeated_io_checks(tmp_path, monkeypatch, make_generation):
    data = extra()
    local = b"Procedure Caller() Export\n// local\nCallee.Target();\nEndProcedure\n"
    pair = triple(tmp_path, monkeypatch, make_generation, extra=data, local={**data, MODULE: local})
    plan = read(pair)
    pair.runtime = replace(pair.runtime, snapshot_core=(pair.params["semantic_module"], pair.params["semantic_sha256"]))
    side, saved, raw = draft_side(pair, content=local)
    assert pair.git("rev-parse", side["draft_commit"] + "^{tree}") == plan["current"]["tree"]
    assert plan["plan"]["total_paths"] == 1024 and saved["revision"] == 1 and raw == local
    assert plan["base"]["files"] == plan["current"]["files"] == plan["upstream"]["files"] == 1024
    print("same tree", plan["current"]["tree"], "inputs", saved["proposal_content_id"])


@native
@pytest.mark.skipif(not os.getenv("RENTGEN_CHECKPOINT_CONTROL_ROOT"), reason="A reviewed control checkout is required")
def test_same_cli_read_and_saved_bytes_on_a_full_snapshot(tmp_path, monkeypatch, make_generation):
    g, runtime, (lib, digest, _) = owned_installation(tmp_path, monkeypatch, make_generation, extra())
    with g.state.transaction(g.owner, write=True) as tx:
        grant_membership(tx, g.principal, {"project:read", "source:edit"})
    control = Path(os.environ["RENTGEN_CHECKPOINT_CONTROL_ROOT"]).resolve(strict=True)
    old = tmp_path / "earlier"
    old.mkdir()
    apps = {"before": (private_launcher(old, root=control), []),
            "after": (private_launcher(tmp_path), ["--semantic-module", lib, "--semantic-sha256", digest])}
    original = g.contents[MODULE]
    ref = SourceRef(g.snapshot, "base", MODULE, sha256(original).hexdigest())
    saved_ref = tmp_path / "ref.json"
    saved_ref.write_text(json.dumps(asdict(ref)), encoding="utf-8")
    ctx = runtime.state_context(g.principal, PROJECT)
    original_head = runtime.head(g.principal, PROJECT)
    assert len(g.contents) == 1024
    samples, outputs, drafts = [], {}, set()
    for trial in range(6):
        for name in (["before", "after"] if trial % 2 == 0 else ["after", "before"]):
            launcher, flags = apps[name]
            def call(command, *options):
                return measure([sys.executable, "-I", "-B", "-X", "utf8", launcher, command,
                                "--registry", runtime.registry_path, "--project", PROJECT,
                                "--snapshot", g.snapshot.snapshot_id, *flags, *options], tmp_path)
            read_cost, source = call("source-read", "--layer", "base", "--path", MODULE, "--base64")
            assert source == outputs.setdefault("read", source)
            assert source["ref"] == asdict(ref) and base64.b64decode(source["data"], validate=True) == original
            draft, operation = str(uuid4()), str(uuid4())
            save_cost, saved = call("draft-start", "--source-ref-json", saved_ref, "--draft-id", draft,
                                    "--operation-id", operation, "--title", "Paired full snapshot")
            assert saved["draft_id"] == draft and saved["operation_id"] == operation and saved["revision"] == 1
            assert saved["source_ref"] == asdict(ref) and saved["outcome"] == "committed"
            comparable = {k: v for k, v in saved.items() if k not in {"draft_id", "operation_id", "recorded_at"}}
            assert comparable == outputs.setdefault("save", comparable)
            stored, proposal = draft_editing._stored(ctx, draft, 1)
            assert stored["receipt"] == saved and proposal.source_ref == ref
            assert proposal.content_id == saved["proposal_content_id"] and proposal.replacement_bytes == original
            drafts.add(draft)
            samples.append(dict(trial=trial+1, name=name, calls=dict(read=read_cost, save=save_cost)))
    assert len(drafts) == len(samples) == 12 and runtime.head(g.principal, PROJECT) == original_head
    result = dict(files=len(g.contents), library=digest, snapshot=g.snapshot.snapshot_id,
                  outputs={key: stable_hash(value) for key, value in outputs.items()}, samples=samples)
    (tmp_path / "snapshot-facade-pairs.json").write_text(json.dumps(result), encoding="utf-8")
    for operation in ["read", "save"]:
        for name in apps:
            trials = [s["calls"][operation] for s in samples if s["name"] == name]
            print(operation, name, statistics.median(row["ns"] for row in trials)/1e6,
                  statistics.median(row["rss_bytes"] for row in trials)/1048576)
