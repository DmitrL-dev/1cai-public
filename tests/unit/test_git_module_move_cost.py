"""Compare ordinary path reviews with one query following a retained module by UUID."""
import itertools
import json
import os
from pathlib import Path
import statistics

import pytest

from test_git_module_moves import history, moved_name
from test_git_module_review_cost import measure
from test_posix_snapshot_session import make_generation
from test_retained_git_base import arguments, sha
from test_retained_git_plan import read
from test_semantic_core import native, private_launcher


@native
@pytest.mark.skipif(not os.getenv("RENTGEN_MOVE_CONTROL_ROOT") or not os.getenv("RENTGEN_MOVE_CONTROL"),
                    reason="Needs a trusted control checkout and its matching native library")
@pytest.mark.parametrize("edt", [False, True], ids=["xml", "edt"])
def test_comparable_review_across_pages(tmp_path, monkeypatch, make_generation, edt):
    pair, path = history(tmp_path, monkeypatch, make_generation, edt=edt, split=True, padded=True)
    first = read(pair)
    cursor = first["plan"]["next_cursor"]
    assert cursor
    last = read(pair, plan_cursor=cursor)
    assert last["plan"]["next_cursor"] is None
    pin = first["plan"]["plan_id"]
    roles = ("base", "current", "upstream")
    assert all(first[r]["files"] == 1024 for r in roles)
    control = Path(os.environ["RENTGEN_MOVE_CONTROL"]).resolve(strict=True)
    root = Path(os.environ["RENTGEN_MOVE_CONTROL_ROOT"]).resolve(strict=True)
    before = dict(semantic_module=control, semantic_sha256=sha(control.read_bytes()))
    assert before["semantic_sha256"] != pair.params["semantic_sha256"]
    (tmp_path / "older").mkdir()
    old = private_launcher(tmp_path / "older", root=root)
    new = private_launcher(tmp_path)
    options = dict(**pair.selected, expect_plan_id=pin)

    def separate(launcher, **extra):
        # Give the path-only control the exact destination and cursor for free.
        return [arguments(pair, launcher, **options, **extra, plan_module=path),
                arguments(pair, launcher, **options, **extra, plan_module=moved_name(path), plan_cursor=cursor)]

    commands = {"before": separate(old, **before), "plain": separate(new),
                "follow": [arguments(pair, new, **options, follow_plan_module=path)]}
    samples, identities, checks = [], {}, {}
    for trial, order in enumerate(itertools.permutations(commands), 1):
        for name in order:
            calls = []
            for index, command in enumerate(commands[name]):
                cost, data = measure(command, tmp_path)
                calls.append(cost)
                assert data["git_base"] == (first, last)[index]
                review = data["module_review"]
                key = "follow" if name == "follow" else ("old_path", "new_path")[index]
                assert review == checks.setdefault(key, review)
                if name == "follow":
                    assert review["state"] == "path_changed"
                    assert review["move_pages"] == [{"offset": 128, "items": last["plan"]["items"]}]
                else:
                    assert review["state"] == "presence_changed"
                for side in roles:
                    if name != "follow" and (side == "current") != bool(index):
                        assert review[side] is None
                    else:
                        assert review[side] and review[side] == identities.setdefault(side, review[side])
            samples.append(dict(trial=trial, name=name, calls=calls))
    assert len(samples) == 18 and len(identities) == 3 and len(checks) == 3
    result = dict(control=before["semantic_sha256"], current=pair.params["semantic_sha256"],
                  git=pair.params["git_sha256"], evidence_id=first["evidence_id"], plan_id=pin,
                  source_format="edt" if edt else "designer_xml", changed=first["plan"]["changed_paths"],
                  reviews={k: v["review_id"] for k, v in checks.items()},
                  input_ids=[identities[r]["module_input_id"] for r in roles], samples=samples)
    (tmp_path / "git-move-pairs.json").write_text(json.dumps(result), "utf-8")
    for name in commands:
        values = [(sum(c["ns"] for c in r["calls"])/1e6, max(c["rss_bytes"] for c in r["calls"])/1048576)
                  for r in samples if r["name"] == name]
        print(result["source_format"], name, *map(statistics.median, zip(*values)))
