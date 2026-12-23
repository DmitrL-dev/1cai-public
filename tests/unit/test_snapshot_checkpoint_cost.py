"""Opt-in, paired retained CLI reads with the same fresh and reopened indexes."""
import json
import os
from pathlib import Path
import statistics
import sys

import pytest

from test_git_description_review import CHILD, description_history
from test_git_module_review_cost import measure
from test_posix_snapshot_session import make_generation
from test_retained_git_base import arguments, sha
from test_retained_git_plan import read, stable_hash
from test_semantic_core import native, private_launcher


@native
@pytest.mark.skipif(not os.getenv("RENTGEN_CHECKPOINT_CONTROL_ROOT") or not os.getenv("RENTGEN_CHECKPOINT_CONTROL"),
                    reason="Two trusted builds and the control checkout are required for timing")
def test_paired_cold_reopen_module_and_three_snapshot_reads(tmp_path, monkeypatch, make_generation):
    pair, module = description_history(tmp_path, monkeypatch, make_generation, CHILD, pad_to=512)
    plan = read(pair)
    assert all(plan[s]["files"] == 512 for s in ("base", "current", "upstream"))
    pin = plan["plan"]["plan_id"]
    control = Path(os.environ["RENTGEN_CHECKPOINT_CONTROL"]).resolve(strict=True)
    root = Path(os.environ["RENTGEN_CHECKPOINT_CONTROL_ROOT"]).resolve(strict=True)
    prior = tmp_path / "older"
    prior.mkdir()
    libraries = dict(before=control, after=pair.params["semantic_module"])
    launchers = dict(before=private_launcher(prior, root=root), after=private_launcher(tmp_path))
    digests = {key: sha(Path(lib).read_bytes()) for key, lib in libraries.items()}
    assert digests["before"] != digests["after"] == pair.params["semantic_sha256"]
    samples = []
    outputs = {}
    images = set()
    for trial in range(6):
        for key in (("before", "after") if trial % 2 == 0 else ("after", "before")):
            cache = tmp_path / f"{key}-{trial}"
            cache.mkdir(mode=0o700)
            launcher = launchers[key]
            library = libraries[key]
            base = [sys.executable, "-I", "-B", "-X", "utf8", launcher, "semantic-query",
                    "--registry", pair.runtime.registry_path, "--project", pair.ctx.project_id,
                    "--snapshot", pair.params["snapshot"], "--semantic-module", library,
                    "--semantic-sha256", digests[key], "--semantic-cache", cache, "--query"]
            metrics = {}
            for name, args in (("cold", ["summary"]), ("reopen", ["summary"]),
                               ("inputs", ["inputs", "--path", "base/" + module])):
                metric, output = measure([*base, *args], tmp_path)
                assert output == outputs.setdefault(name, output)
                page = output["semantic"]
                if name == "inputs":
                    assert page["identity"]["path"] == "base/" + module
                else:
                    assert page["scanned" if name == "cold" else "reused"] > 0
                    assert page["reused" if name == "cold" else "scanned"] == 0
                    index, = cache.glob("*.rgs")
                    images.add(sha(index.read_bytes()))
                metrics[name] = metric
            cli = arguments(pair, launcher, **pair.selected, semantic_module=library, semantic_sha256=digests[key],
                            plan_descriptor=CHILD, expect_plan_id=pin)
            metric, result = measure(cli, tmp_path)
            assert result["git_base"] == plan
            link, = result["module_review"]["modules"]
            assert link["upstream"]["module_input_id"] == outputs["inputs"]["semantic"]["module_input_id"]
            assert link["upstream"]["identity"] == outputs["inputs"]["semantic"]["identity"]
            assert result == outputs.setdefault("plan", result)
            metrics["plan"] = metric
            samples.append(dict(trial=trial+1, name=key, calls=metrics))
    assert len(images) == 1 and len(samples) == 12
    proof = dict(libraries=digests, git=pair.params["git_sha256"], plan_id=pin,
                 index=images.pop(), outputs={k:stable_hash(v) for k,v in outputs.items()}, samples=samples)
    (tmp_path / "checkpoint-pairs.json").write_text(json.dumps(proof), "utf-8")
    for op in outputs:
        for key in launchers:
            timings = [s["calls"][op] for s in samples if s["name"] == key]
            print(op, key, statistics.median(x["ns"] for x in timings)/1e6,
                  statistics.median(x["rss_bytes"] for x in timings)/1048576)
