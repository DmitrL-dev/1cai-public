"""Run the same control CLI and Git on unchanged BSL and a changed description."""
import itertools
import json
import os
from pathlib import Path
import statistics

import pytest

from test_git_description_review import CHILD, MDO, description_history
from test_git_module_review_cost import measure
from test_posix_snapshot_session import make_generation
from test_retained_git_base import arguments, sha
from test_retained_git_plan import read
from test_semantic_core import native, private_launcher


@native
@pytest.mark.skipif(not os.getenv("RENTGEN_DESCRIPTOR_CONTROL_ROOT") or not os.getenv("RENTGEN_DESCRIPTOR_CONTROL"),
                    reason="Two trusted builds and the control checkout are required for timing")
@pytest.mark.parametrize("descriptor", [CHILD, MDO], ids=["xml", "edt"])
def test_descriptor_and_the_same_three_module_inputs(tmp_path, monkeypatch, make_generation, descriptor):
    pair, module = description_history(tmp_path, monkeypatch, make_generation, descriptor, pad_to=1024)
    expected = read(pair)
    assert module not in {row["path"] for row in expected["plan"]["items"]}
    pin = expected["plan"]["plan_id"]
    roles = ["base", "current", "upstream"]
    assert all(expected[r]["files"] == 1024 for r in roles)
    control = Path(os.environ["RENTGEN_DESCRIPTOR_CONTROL"]).resolve(strict=True)
    root = Path(os.environ["RENTGEN_DESCRIPTOR_CONTROL_ROOT"]).resolve(strict=True)
    before = dict(semantic_module=control, semantic_sha256=sha(control.read_bytes()))
    assert before["semantic_sha256"] != pair.params["semantic_sha256"]
    (tmp_path / "older").mkdir()
    old = private_launcher(tmp_path / "older", root=root)
    new = private_launcher(tmp_path)
    commands = {
        "before": arguments(pair, old, **pair.selected, **before),
        "plain": arguments(pair, new, **pair.selected),
        "inspect": arguments(pair, new, **pair.selected, plan_descriptor=descriptor, expect_plan_id=pin),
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
                link, = review["modules"]
                assert link["state"] == "same_identity" and link["same_bsl"] and review["action"] == "conflict"
                assert link["path"] == module and not link["descriptors_match"]
                checks.append(review["review_id"])
                for role in roles:
                    side = link[role]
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
                               "--semantic-cache", tmp_path / "private", "--query", "inputs", "--path", "base/"+module]
                    cost, output = measure(command, tmp_path)
                    page = output["semantic"]
                    fields = (page["module_input_id"], page["identity"])
                    assert fields == identities.setdefault(role, fields)
                    record["sides"].append(cost)
            samples.append(dict(trial=trial+1, name=key, **record))
    assert len(set(checks)) == 1 and len(checks) == 6
    result = dict(source_format="edt" if descriptor == MDO else "designer_xml",
                  control=before["semantic_sha256"], current=pair.params["semantic_sha256"],
                  git=pair.params["git_sha256"], evidence_id=expected["evidence_id"], plan_id=pin,
                  review_id=checks[0], input_ids=[identities[r][0] for r in roles], samples=samples)
    (tmp_path / "git-descriptor-pairs.json").write_text(json.dumps(result), "utf-8")
    for name in [*commands, "separate"]:
        values = []
        for row in samples:
            if row["name"] != ("before" if name == "separate" else name):
                continue
            calls = [row["plan"]] + (row["sides"] if name == "separate" else [])
            values.append((sum(call["ns"] for call in calls)/1e6, max(call["rss_bytes"] for call in calls)/1048576))
        print(result["source_format"], name, *map(statistics.median, zip(*values)))
