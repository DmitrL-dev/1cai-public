"""The cross-host experiment admits only the two public teaching outcomes."""
import hashlib
import json

import pytest
import yaml

from scripts.verification import expense_restore as restore
from scripts.verification import expense_users as users


def compact(data):
    return json.dumps(data, ensure_ascii=False, separators=(",", ":")).encode()


def fixture(winner, final):
    initial = json.loads((users.FIXTURES / "opening.json").read_bytes())
    issue = json.loads((users.FIXTURES / "issue.json").read_bytes())
    amount = {22102: 102500, 22103: 107500}[winner]
    cancel = dict(op="cancel", document="RN-001", expected_revision=1, lines=[])
    lines = [*issue["command"]["lines"][:2], dict(sku="CABLE", milli=amount)]
    change = dict(issue["command"], expected_revision=2, lines=lines)
    entries = [issue, dict(issue, request_id=f"Q{winner}:RACE-C", command=cancel),
               dict(issue, request_id=f"Q{winner}:RACE-P", command=change)]
    if final:
        entries.append(dict(issue, request_id="AFTER-RACE", command=dict(cancel, expected_revision=3)))
    history = dict(schema="rentgen.expense.history/3", initial=initial, entries=entries)
    return compact(dict(schema="rentgen.expense.backup/1", history=history,
                        sha256=hashlib.sha256(compact(history)).hexdigest())) + b"\n"


@pytest.mark.parametrize("winner", [22102, 22103])
@pytest.mark.parametrize("final", [False, True])
def test_no_other_journal_or_policy_can_cross_hosts(tmp_path, winner, final):
    packet = fixture(winner, final)
    (tmp_path / "move-input.json").write_bytes(packet)
    if final:
        (tmp_path / "restore.json").write_bytes(b"{}")
    assert restore.incoming(tmp_path, final, winner) == packet
    for uid in (0, 23102, 22103 if winner == 22102 else 22102):
        with pytest.raises(ValueError):
            users.checked_move(packet, uid, final=final)
    for wrong in (packet[:-1], packet + b"\n", fixture(winner, not final),
                  packet.replace(b"RN-001", b"RN-002"), packet.replace(b"Q22", b"Q23")):
        with pytest.raises(ValueError):
            users.checked_move(wrong, winner, final=final)
    (tmp_path / "access.json").write_bytes(b"{}")
    with pytest.raises(AssertionError):
        restore.incoming(tmp_path, final, winner)


@pytest.mark.parametrize("winner", [22102, 22103])
def test_both_receipts_must_bind_the_same_winner_in_this_attempt(winner):
    pair = [hashlib.sha256(fixture(winner, final)).hexdigest() for final in (False, True)]
    summary = dict(original_sha256=pair[0], final_sha256=pair[1],
                   no_implicit_grants=True, revoked_retry_denied=True)
    origin = dict(source="a" * 40, run="12", attempt="2", cli="b" * 64, image=users.IMAGE,
                  schema=1, scope="synthetic-linux-warehouse-users", native_session=False,
                  controls=dict(quantity_transfer=summary.copy(), quantity_rebind=summary))
    args = origin["source"], "12", "2", origin["cli"]
    assert restore.selected(origin, *args) == winner
    for key in ("source", "run", "attempt", "cli", "image", "native_session"):
        with pytest.raises(AssertionError):
            restore.selected(dict(origin, **{key: "other"}), *args)
    other = 22102 if winner == 22103 else 22103
    summary["final_sha256"] = hashlib.sha256(fixture(other, True)).hexdigest()
    with pytest.raises(AssertionError):
        restore.selected(origin, *args)
    origin["controls"]["quantity_transfer"] = summary.copy()
    with pytest.raises(ValueError):
        restore.selected(origin, *args)


def test_fresh_jobs_share_only_pinned_executable_and_teaching_files():
    root = users.ROOT / ".github/workflows"
    jobs = yaml.safe_load((root / "expense.yml").read_bytes())["jobs"]
    transfer, = [s for s in jobs["independent"]["steps"]
                 if s.get("with", {}).get("name") == "expense-move-source"]
    assert transfer["if"] == "matrix.check == 'users'"
    assert transfer["with"]["path"] == "output/expense/move-input.json"
    for name, required, returning in (("continue-journal", "independent", False),
                                      ("reopen-journal", "continue-journal", True)):
        assert jobs[name] == {
            "needs": ["replay", required], "uses": "./.github/workflows/expense-restore.yml",
            "with": {"returning": returning, "archive": "${{ needs.replay.outputs.artifact_id }}",
                     "cli": "${{ needs.replay.outputs.cli_sha256 }}"}}
    job = yaml.safe_load((root / "expense-restore.yml").read_bytes())["jobs"]["restore"]
    assert job["runs-on"] == "${{ inputs.returning && 'ubuntu-22.04' || 'ubuntu-24.04' }}"
    download, receipt, backup = [s["with"] for s in job["steps"]
                                 if s.get("uses", "").startswith("actions/download-artifact@")]
    assert download["artifact-ids"] == "${{ inputs.archive }}"
    assert receipt == dict(name="expense-users-linux", path="output/reference")
    assert backup == dict(name="${{ inputs.returning && 'expense-move-continued' || 'expense-move-source' }}",
                          path="output/received")
    run, = [step["run"] for step in job["steps"] if "run" in step]
    assert run.index("sha256sum -c -") < run.index("install -m 555") < run.index("expense_restore.py")
    assert "docker pull " + users.IMAGE in run
    assert job["steps"][-1]["with"]["path"] == "output/restored/"
