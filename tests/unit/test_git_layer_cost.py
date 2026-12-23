"""Measure the two prior path checks and the explicit one-step layer review."""
import itertools
import json
import os
from pathlib import Path
import statistics

import pytest

from test_git_editor_layers import editor_history, project, require_editor, scanner
from test_git_module_review_cost import measure
from test_retained_git_base import arguments, sha
from test_semantic_core import native, private_launcher


@native
@require_editor
@pytest.mark.skipif(not os.getenv("RENTGEN_LAYER_CONTROL_ROOT") or not os.getenv("RENTGEN_LAYER_CONTROL"),
                    reason="Two trusted builds and the control checkout are required for timing")
def test_same_module_inputs_across_layers(tmp_path, project, request, monkeypatch):
    pair = editor_history(tmp_path, project, request, monkeypatch)
    origin, target = "addon/" + pair.fixture.UPDATE_PATH, "base/" + pair.fixture.UPDATE_PATH
    plan = pair.page["plan"]
    pin = plan["plan_id"]
    assert plan["total_paths"] == 19
    control = Path(os.environ["RENTGEN_LAYER_CONTROL"]).resolve(strict=True)
    root = Path(os.environ["RENTGEN_LAYER_CONTROL_ROOT"]).resolve(strict=True)
    before = dict(semantic_module=control, semantic_sha256=sha(control.read_bytes()))
    assert before["semantic_sha256"] != pair.params["semantic_sha256"]
    (tmp_path / "older").mkdir()
    old = private_launcher(tmp_path / "older", root=root)
    new = private_launcher(tmp_path)
    previous = dict(follow_plan_module=origin, expect_plan_id=pin)
    commands = {
        "before": arguments(pair, old, **previous, **before),
        "plain": arguments(pair, new, **previous),
        "inspect": arguments(pair, new, **previous, current_module_layer="base", upstream_module_layer="base"),
    }
    # Give the earlier build the exact new path for free.
    second = arguments(pair, old, plan_module=target, expect_plan_id=pin, **before)
    samples = []
    sides = {}
    reviews = {}
    roles = ("base", "current", "upstream")

    def confirm(name, observation, present):
        assert observation["git_base"] == pair.page
        review = observation["module_review"]
        assert review["review_id"] == reviews.setdefault(name, review["review_id"])
        assert not review["write_allowed"]
        for role in roles:
            side = review[role]
            if role in present:
                assert side and side == sides.setdefault(role, side)
            else:
                assert side is None
        return review

    for trial, order in enumerate(itertools.permutations(commands), 1):
        for key in order:
            metric, result = measure(commands[key], tmp_path)
            record = dict(trial=trial, name=key, plan=metric, sides=[])
            if key == "inspect":
                view = confirm("transfer", result, roles)
                assert view["schema"] == 3 and view["state"] == "layer_changed"
                assert view["locations"] == dict(base=origin, current=target, upstream=target)
            else:
                view = confirm("origin", result, ("base",))
                assert view["state"] == "presence_changed" and view["schema"] == 2
                if key == "before":
                    cost, other = measure(second, tmp_path)
                    page = confirm("target", other, roles[1:])
                    assert page["schema"] == 1 and page["action"] == "conflict"
                    record["sides"].append(cost)
            samples.append(record)

    assert len(set(reviews.values())) == 3
    assert sides["current"]["identity"]["sha256"] != sides["upstream"]["identity"]["sha256"]
    data = dict(control=before["semantic_sha256"], current=pair.params["semantic_sha256"],
                git=pair.params["git_sha256"], evidence_id=pair.page["evidence_id"], plan_id=pin,
                files={role: pair.page[role]["files"] for role in roles}, paths=plan["total_paths"],
                reviews=reviews, input_ids=[sides[r]["module_input_id"] for r in roles], samples=samples)
    (tmp_path / "git-layer-pairs.json").write_text(json.dumps(data), "utf-8")
    for name in [*commands, "separate"]:
        values = []
        for row in samples:
            if row["name"] == ("before" if name == "separate" else name):
                calls = [row["plan"]] + (row["sides"] if name == "separate" else [])
                values.append((sum(c["ns"] for c in calls)/1e6, max(c["rss_bytes"] for c in calls)/1048576))
        print(name, *map(statistics.median, zip(*values)))
