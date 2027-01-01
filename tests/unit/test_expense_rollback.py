"""The version rollback CI is restricted to exact teaching files on fresh hosts."""
import hashlib
import json

import pytest
import yaml

from scripts.verification import expense_rollback as rollback
from tests.unit.test_expense_restore import compact, fixture


def five(uid):
    data = json.loads(fixture(uid, True))
    history = data["history"]
    issue = history["entries"][0]
    history["entries"].append(dict(issue, request_id="AFTER-RETURN",
                                   command=dict(issue["command"], expected_revision=4)))
    data["sha256"] = hashlib.sha256(compact(history)).hexdigest()
    return compact(data) + b"\n"


@pytest.mark.parametrize("uid,amount", [(22102, 110000), (22103, 115000)])
def test_every_backup_report_and_repeated_reply_has_an_independent_pin(uid, amount):
    full = five(uid)
    assert rollback.packet(full, uid, 5) == full
    for wrong in (full[:-1], full + b"\n", full.replace(b"AFTER-RETURN", b"AFTER-REPLAY"),
                  five(22103 if uid == 22102 else 22102), fixture(uid, False), fixture(uid, True)):
        with pytest.raises(ValueError):
            rollback.packet(wrong, uid, 5)
    for count in (0, 2, 6, 5.0, True):
        with pytest.raises(ValueError):
            rollback.packet(full, uid, count)

    # Manual movement and stock expectations in opening order, independent
    # of both the CLI's report and the journal-check implementation.
    history = json.loads(full)["history"]
    steps = []
    for i, (cable, socket) in enumerate([(-12500, -4000), (12500, 4000), (-amount, -4000),
                                          (amount, 4000), (-12500, -4000)], 1):
        balances = history["initial"]["opening"]
        if i % 2:
            balances = [dict(sku="CABLE", milli=120000 + cable), dict(sku="SOCKET", milli=36000), *balances[2:]]
        step = dict(document="RN-001", op="post" if i % 2 else "cancel", revision=i, posted=i % 2 == 1,
                    status="OK", movements=[dict(sku="CABLE", delta_milli=cable),
                                            dict(sku="SOCKET", delta_milli=socket)], balances=balances)
        steps.append(step)
        if i >= 3:
            scenario = dict(history["initial"], commands=[item["command"] for item in history["entries"][:i]])
            trace = dict(schema="rentgen.expense.trace/1", warehouse="SKLAD-01", steps=steps)
            raw = compact(dict(scenario=scenario, trace=trace)) + b"\n"
            assert hashlib.sha256(raw).hexdigest() == rollback.REPORTS[uid][i - 3]
        if i >= 4:
            receipt = dict(schema="rentgen.expense.receipt/1", request_id=history["entries"][i - 1]["request_id"],
                           position=i, step=step)
            expected = rollback.CANCELLED[uid] if i == 4 else rollback.POSTED
            assert hashlib.sha256(compact(receipt) + b"\n").hexdigest() == expected


@pytest.mark.parametrize("stage", ["update", "return", "verify"])
def test_only_the_expected_pair_can_be_restored(tmp_path, stage):
    folder = tmp_path / "in"
    assert rollback.incoming(folder, "seed") == {}
    folder.mkdir()
    expected = {}
    with pytest.raises(AssertionError):
        rollback.incoming(folder, "seed")
    for uid, label in ((22102, "short"), (22103, "long")):
        n = {"update": 3, "return": 4, "verify": 5}[stage]
        expected[uid, n] = five(uid) if n == 5 else fixture(uid, n == 4)
        (folder / f"{label}.json").write_bytes(expected[uid, n])
        if stage == "verify":
            expected[uid, 4] = fixture(uid, True)
            (folder / f"{label}-prior.json").write_bytes(expected[uid, 4])
    assert rollback.incoming(folder, stage) == expected
    path = folder / "short.json"
    raw = path.read_bytes()
    path.write_bytes((folder / "long.json").read_bytes())
    with pytest.raises(ValueError):
        rollback.incoming(folder, stage)
    path.write_bytes(raw)
    (folder / "access.json").write_bytes(b"{}")
    with pytest.raises(AssertionError):
        rollback.incoming(folder, stage)


def test_installation_selects_one_executable_before_executing_and_publishes_no_policy():
    root = rollback.ROOT
    workflows = root / ".github/workflows"
    jobs = yaml.safe_load((workflows / "expense.yml").read_bytes())["jobs"]
    previous = None
    for stage in ("seed", "update", "return", "verify"):
        args = dict(stage=stage, archive="${{ needs.replay.outputs.artifact_id }}",
                    cli="${{ needs.replay.outputs.cli_sha256 }}")
        if previous:
            args["incoming"] = "${{ needs." + previous + ".outputs.handoff }}"
        job = jobs["rollback-" + stage]
        assert job == {"needs": ["replay"] + ([previous] if previous else []),
                       "uses": "./.github/workflows/expense-rollback.yml", "with": args}
        previous = "rollback-" + stage
    flow = yaml.safe_load((workflows / "expense-rollback.yml").read_bytes())
    assert flow["permissions"] == {"contents": "read"}
    job = flow["jobs"]["transition"]
    old = json.loads((root / "docs/product/evidence/expense-ed3e296.json").read_bytes())
    assert job["env"]["PRIOR_SOURCE"] == old["source"] == rollback.PREVIOUS
    assert job["env"]["PRIOR_CLI"] == old["local"]["cli"] == rollback.PRIOR_CLI
    steps = job["steps"]
    checkouts = [s for s in steps if s.get("uses", "").startswith("actions/checkout@")]
    assert len(checkouts) == 2 and all(s["with"]["persist-credentials"] is False for s in checkouts)
    assert checkouts[1]["with"]["ref"] == "${{ env.PRIOR_SOURCE }}"
    assert checkouts[1]["if"] == "inputs.stage == 'seed' || inputs.stage == 'return'"
    download, receive = [s for s in steps if s.get("uses", "").startswith("actions/download-artifact@")]
    assert download["with"]["artifact-ids"] == "${{ inputs.archive }}"
    assert download["if"] == "inputs.stage == 'update' || inputs.stage == 'verify'"
    assert receive["with"]["artifact-ids"] == "${{ inputs.incoming }}" and receive["if"] == "inputs.stage != 'seed'"
    command, = [s["run"] for s in steps if "expense_rollback.py" in s.get("run", "")]
    assert command.index("sha256sum -c -") < command.index("install -m 555") < command.index("expense_rollback.py")
    assert "docker pull " + rollback.users.IMAGE in command
    transfer, proof = [s for s in steps if s.get("uses", "").startswith("actions/upload-artifact@")]
    assert transfer["if"] == "inputs.stage != 'verify'" and transfer["with"]["path"] == "output/rollback/"
    assert proof["with"]["path"] == "output/rollback.json"
