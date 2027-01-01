"""Carry a fixed synthetic journal between fresh hosted Linux installations.

No customer path, arbitrary backup, grants or caller-provided UID mapping is
accepted. The receiving process mounts only the verified release executable.
"""
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys

if __package__:
    from . import expense_users as users
else:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    try:
        import expense_users as users
    finally:
        sys.path.pop(0)


ROOT = users.ROOT
OUTPUT = ROOT / "output"
TARGET = OUTPUT / "restored"
RECEIVED = OUTPUT / "received"
ORIGIN = OUTPUT / "reference"
PROFILE = ("24.04", "22.04")


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def read(path, limit):
    assert path.is_file() and not path.is_symlink() and 0 < path.stat().st_size <= limit
    raw = path.read_bytes()
    assert len(raw) == path.stat().st_size
    return raw


def incoming(folder, returning, winner):
    names = {"move-input.json", "restore.json"} if returning else {"move-input.json"}
    assert folder.is_dir() and not folder.is_symlink()
    assert {f.name for f in folder.iterdir()} == names
    raw = read(folder / "move-input.json", 1081)
    return users.checked_move(raw, winner, final=returning)


def selected(origin, commit, run, attempt, cli):
    assert (origin["source"], origin["run"], origin["attempt"], origin["cli"]) == (commit, run, attempt, cli)
    assert origin["schema"] == 1 and origin["scope"] == "synthetic-linux-warehouse-users"
    assert origin["image"] == users.IMAGE and origin["native_session"] is False
    controls = origin["controls"]
    moved = controls["quantity_rebind"]
    for name in ("original_sha256", "final_sha256"):
        assert moved[name] == controls["quantity_transfer"][name]
    assert moved["no_implicit_grants"] is True and moved["revoked_retry_denied"] is True
    winner, = [uid for uid, pair in users.MOVE_SHA256.items()
               if pair == (moved["original_sha256"], moved["final_sha256"])]
    return winner


def replay(container, raw, winner):
    document, choices, grants, requests = users.race_inputs()
    history = json.loads(raw)["history"]
    scenario = dict(history["initial"], commands=[item["command"] for item in history["entries"]])
    with users.child(container, users.OWNER, users.GUEST_CLI, "run", "-") as proc:
        reply, err = proc.communicate(users.reply_bytes(scenario), timeout=users.TIMEOUT)
        report = users.success((proc.returncode, reply, err))
    assert report["scenario"] == scenario
    count = len(scenario["commands"])
    assert [row["revision"] for row in report["trace"]["steps"]] == list(range(1, count + 1))
    backup = dict(sha256=sha(raw), warehouse=scenario["warehouse"], entries=count, bytes=len(raw))
    expected = dict(schema="rentgen.expense.quantity/1", document=document, revision=3, posted=True,
                    line=3, new_milli=choices[winner])
    return raw, backup, report, grants, requests, winner, expected


def record(context, position, winner, result, full):
    prev, final = users.MOVE_SHA256[winner]
    return dict(context, step=position + 1, ubuntu=PROFILE[position], accounts=list(users.MOVE_UIDS[position]),
                input_sha256=final if position else prev, input_entries=3 + position,
                output_sha256=final, output_entries=4, added_entries=1 - position,
                request_sha256=sha(users.reply_bytes(result)), report_sha256=sha(users.reply_bytes(full)),
                closing_milli={row["sku"]: row["milli"] for row in result["step"]["balances"]},
                fresh_store=True, policy_absent=True, regrant_required=True, former_accounts_denied=True,
                revoked_retry_denied=True, original_reply_identical=True, conflict_refused=True,
                stale_refused=True, bad_pin_refused=True, overwrite_refused=True, repeated_return_identical=True)


def main():
    if not __debug__:
        raise RuntimeError("Assertions required")
    assert len(sys.argv) == 2 and sys.argv[1] in ("continue", "reopen")
    returning = sys.argv[1] == "reopen"
    step = int(returning)
    assert os.environ["HOST_KIND"] == "github-hosted" and os.environ["GITHUB_ACTIONS"] == "true"
    assert sys.platform == "linux" and os.getuid() != 0 and platform.machine() == "x86_64"
    release = platform.freedesktop_os_release()
    assert release["ID"] == "ubuntu" and release["VERSION_ID"] == PROFILE[step]
    commit = os.environ["GITHUB_SHA"]
    run, attempt = os.environ["GITHUB_RUN_ID"], os.environ["GITHUB_RUN_ATTEMPT"]
    assert all(re.fullmatch("[1-9][0-9]*", value) for value in (run, attempt))
    head, tree = subprocess.check_output(["git", "rev-parse", "HEAD", "HEAD^{tree}"], cwd=ROOT, text=True).splitlines()
    assert commit == head and re.fullmatch("[a-f0-9]{40}", commit)
    cli = sha(read(users.CLI, 16 * 1024 * 1024))
    assert cli == os.environ["RENTGEN_CLI_SHA256"]
    assert list(users.OUT.iterdir()) == [users.CLI] and os.access(users.CLI, os.X_OK)
    assert list(ORIGIN.iterdir()) == [ORIGIN / "warehouse-users.json"] and not ORIGIN.is_symlink()
    origin = read(ORIGIN / "warehouse-users.json", 32768)
    winner = selected(json.loads(origin), commit, run, attempt, cli)
    raw = incoming(RECEIVED, returning, winner)
    context = dict(schema=1, scope="synthetic-expense-host-recovery", source=commit, tree=tree,
                   run=run, attempt=attempt, cli=cli, image=users.IMAGE, origin_sha256=sha(origin),
                   native_session=False, release_authority=False)
    with users.sandbox(cli_only=True) as container:
        handoff = replay(container, raw, winner)
        after, result, accounts = users.transfer_node(container, handoff, step, remap=True)
        restored, backup, report = after[:3]
        assert accounts == list(users.MOVE_UIDS[step])
        users.checked_move(restored, winner, final=True)
        assert backup["sha256"] == sha(restored) and backup["entries"] == 4
        assert report == replay(container, restored, winner)[2]
    proof = record(context, step, winner, result, report)
    assert proof["closing_milli"] == dict(CABLE=120000, SOCKET=40000, SWITCH=24000, DUCT=75000)
    assert sha(read(users.CLI, 16 * 1024 * 1024)) == cli and incoming(RECEIVED, returning, winner) == raw
    if returning:
        expected = users.reply_bytes(record(context, 0, winner, result, report)) + b"\n"
        assert read(RECEIVED / "restore.json", 4096) == expected and restored == raw
    TARGET.mkdir(mode=0o700)
    if not returning:
        with (TARGET / "move-input.json").open("xb") as stream:
            stream.write(restored)
    with (TARGET / "restore.json").open("xb") as stream:
        stream.write(users.reply_bytes(proof) + b"\n")


if __name__ == "__main__":
    main()
