"""Comparative CLI runs over identical owned Git commits, retained data and HEAD."""
import itertools
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import time

import pytest

from test_git_module_review import FORM_MODULE, INCOMING, LOCAL
from test_posix_snapshot_session import make_generation
from test_retained_git_base import arguments, sha
from test_retained_git_plan import read, triple
from test_semantic_core import BOUND_FORM, native, private_launcher


def measure(command, folder):
    timer = ["-l"] if sys.platform == "darwin" else ["-f", "rss_kib=%M"]
    start = time.perf_counter_ns()
    trial = subprocess.run(["/usr/bin/time", *timer, *command], cwd=folder,
                           capture_output=True, timeout=240)
    elapsed = time.perf_counter_ns() - start
    assert trial.returncode == 0, (trial.stdout[:300], trial.stderr[:200])
    lines = trial.stderr.decode().splitlines()
    if sys.platform == "darwin":
        peak, = [int(s.split()[0]) for s in lines if "maximum resident set size" in s]
    else:
        peak, = [1024*int(s.split("=")[1]) for s in lines if s.startswith("rss_kib=")]
    assert min(elapsed, peak) > 0
    return dict(ns=elapsed, rss_bytes=peak), json.loads(trial.stdout)["result"]


@native
@pytest.mark.skipif(not os.getenv("RENTGEN_REVIEW_CONTROL_ROOT") or not os.getenv("RENTGEN_REVIEW_CONTROL"),
                    reason="Two trusted builds and the control checkout are required for timing")
def test_same_plan_and_three_module_inputs_before_and_after(tmp_path, monkeypatch, make_generation):
    extra = {**BOUND_FORM[1], **{f"Templates/T{i:04}.bin": b"x"*8192 for i in range(1018)}}
    pair = triple(tmp_path, monkeypatch, make_generation, extra=extra, source_format="designer_xml",
                  local={**extra, FORM_MODULE: LOCAL}, incoming={FORM_MODULE: INCOMING})
    expected = read(pair)
    pin = expected["plan"]["plan_id"]
    roles = ["base", "current", "upstream"]
    assert all(expected[r]["files"] == 1024 for r in roles)
    control = Path(os.environ["RENTGEN_REVIEW_CONTROL"]).resolve(strict=True)
    root = Path(os.environ["RENTGEN_REVIEW_CONTROL_ROOT"]).resolve(strict=True)
    before = dict(semantic_module=control, semantic_sha256=sha(control.read_bytes()))
    assert before["semantic_sha256"] != pair.params["semantic_sha256"]
    (tmp_path / "older").mkdir()
    old = private_launcher(tmp_path / "older", root=root)
    new = private_launcher(tmp_path)
    commands = {
        "before": arguments(pair, old, **pair.selected, **before),
        "plain": arguments(pair, new, **pair.selected),
        "inspect": arguments(pair, new, **pair.selected, plan_module=FORM_MODULE, expect_plan_id=pin),
    }
    samples = []
    identities = {}
    checks = []
    for trial, order in enumerate(itertools.permutations(commands)):
        for key in order:
            metric, result = measure(commands[key], tmp_path)
            assert result["git_base"] == expected
            if key == "inspect":
                review = result["module_review"]
                assert review["state"] == "same_identity" and review["action"] == "conflict"
                checks.append(review["review_id"])
                for role in roles:
                    side = review[role]
                    fields = (side["module_input_id"], side["identity"])
                    assert fields == identities.setdefault(role, fields)
            else:
                assert set(result) == {"git_base"}
            record = dict(plan=metric, sides=[])
            if key == "before":
                for role in roles:
                    command = [*commands[key][:6], "semantic-query", "--registry", pair.runtime.registry_path,
                               "--project", pair.ctx.project_id, "--snapshot", expected[role]["snapshot"]["snapshot_id"],
                               "--semantic-module", control, "--semantic-sha256", before["semantic_sha256"],
                               "--semantic-cache", tmp_path / "private", "--query", "inputs", "--path", "base/"+FORM_MODULE]
                    cost, output = measure(command, tmp_path)
                    page = output["semantic"]
                    fields = (page["module_input_id"], page["identity"])
                    assert fields == identities.setdefault(role, fields)
                    record["sides"].append(cost)
            samples.append(dict(trial=trial+1, name=key, **record))
    assert len(set(checks)) == 1 and len(checks) == 6
    result = dict(control=before["semantic_sha256"], current=pair.params["semantic_sha256"],
                  git=pair.params["git_sha256"], evidence_id=expected["evidence_id"], plan_id=pin,
                  review_id=checks[0], input_ids=[identities[r][0] for r in roles], samples=samples)
    (tmp_path / "git-review-pairs.json").write_text(json.dumps(result), "utf-8")
    for name in [*commands, "separate"]:
        values = []
        for row in samples:
            if row["name"] != ("before" if name == "separate" else name):
                continue
            calls = [row["plan"]] + (row["sides"] if name == "separate" else [])
            values.append((sum(call["ns"] for call in calls)/1e6, max(call["rss_bytes"] for call in calls)/1048576))
        print(name, *map(statistics.median, zip(*values)))
