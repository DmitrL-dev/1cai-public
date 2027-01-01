"""Run one step of a fixed reader upgrade, rollback with writes and recovery.

Only two public teaching journals can cross the hosted job boundary. At no
point does a guest see the alternate executable, another guest's filesystem
or a previous access policy. No command accepts a user path or a database.
"""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys

if __package__:
    from . import expense_restore as restore, expense_upgrade as upgrade
else:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    try:
        import expense_restore as restore
        import expense_upgrade as upgrade
    finally:
        sys.path.pop(0)


users = restore.users
sha, line = restore.sha, upgrade.line
ROOT, STOCK, PRIVATE = users.ROOT, users.STOCK, users.PRIVATE
TARGET, RECEIVED = ROOT / "output/rollback", ROOT / "output/received"
PREVIOUS = "ed3e296ac3fe83f2879a6c7e920005d425a677a5"
PRIOR_CLI = "f6aef5217888acfa90bd9adaf51db102ef3efa82c740c37703e41b5250b04a9e"
STAGES = ("seed", "update", "return", "verify")
CASES = {users.ALICE: "short", users.BOB: "long"}
# Three and four entries have the same external pins as the cross-host
# cancellation fixture. Five includes a new owner request after rollback.
FIFTH = {
    users.ALICE: "c4baabadf3bffd8f2fefc07971d9a0fd11ef696dfe8a3284294432149009363e",
    users.BOB: "ce2d04e7fe9a355a74789ed158f41edec60470ad084fb2dec8868e1e41484640",
}
# Exact compact "journal report" stdout, including the final newline.
REPORTS = {
    users.ALICE: ("76cc72c98ed116ca7f0f43893d1fc60d5e52ecbe6244e9f3d2d51f8ac3030f19",
                  "ca92af55543f0c7992c5ac62d6f876c8e792c61534590bdcef0c419bb7a546c1",
                  "57d8ab4cd6136e311f1632693562245b5e26ccd8bb01d968937d6169287ae93a"),
    users.BOB: ("66a2a543f4cdaafd73823f0d3ddb9218b1511c0fda0c53aff188a9516307eb00",
                "fdac31ec22f90d50df6a66d3ea16f45c0fd2764b1dbc6eed3f3e9443ee6427f0",
                "7a6f86b5db7520cbadca1fabcbc43d1d1eb17d6152336e51cd1d5c0a25f1906d"),
}
CANCELLED = {
    users.ALICE: "2fec804a1c0756c8758c4b5550875ce61b225629483f5141e4ea08c0effd53b4",
    users.BOB: "53c698ac83f452f570a367d423711e9e2d82a6e428ffb5ff320be856e300bad7",
}
POSTED = "2e19a25802d10d1c5c91eb79efc5c2c5846d2478c5788cda2d10704c40958f61"


def packet(raw, uid, count):
    if count == 5 and type(count) is int:
        if len(raw) != 1298 or sha(raw) != FIFTH.get(uid):
            raise ValueError("Unexpected post-rollback journal")
        return raw
    if type(count) is not int or count not in (3, 4):
        raise ValueError("Unexpected journal boundary")
    return users.checked_move(raw, uid, final=count == 4)


def incoming(folder, stage):
    if stage == "seed":
        assert not os.path.lexists(folder)
        return {}
    count = {"update": 3, "return": 4, "verify": 5}[stage]
    assert folder.is_dir() and not folder.is_symlink()
    files = {f"{label}.json": (uid, count) for uid, label in CASES.items()}
    if stage == "verify":
        files.update({f"{label}-prior.json": (uid, 4) for uid, label in CASES.items()})
    assert {f.name for f in folder.iterdir()} == set(files)
    return {(uid, size): packet(restore.read(folder / name, 1298), uid, size)
            for name, (uid, size) in files.items()}


@contextmanager
def installed(pin):
    with users.sandbox(cli_only=True) as container:
        def verify():
            assert upgrade.guest(container, "sha256sum", users.GUEST_CLI) == [f"{pin}  {users.GUEST_CLI}"]
            upgrade.guest(container, "test", "!", "-e", users.GUEST_PREVIOUS)
            upgrade.guest(container, "test", "!", "-e", "/peer-cut")
        verify()
        assert not upgrade.guest(container, "ls", "-A", PRIVATE)
        yield upgrade.Journal(container, users.GUEST_CLI)
        verify()


def capture(journal, uid, count, path):
    saved = journal.owner("backup", path)
    assert saved["entries"] == count and saved["warehouse"] == "SKLAD-01"
    raw = users.transfer_bytes(journal.container, path, saved)
    return packet(raw, uid, count)


def seed(journal, uid):
    opening, issue = [json.loads((users.FIXTURES / name).read_bytes()) for name in ("opening.json", "issue.json")]
    upgrade.guest(journal.container, "chmod", "0700", PRIVATE)
    assert journal.owner("init", "-", body=opening)["scenario"] == opening
    users.check_directories(journal.container, users.OWNER, "700")
    assert journal.owner("apply", "-", body=issue)["step"]["revision"] == 1
    doc, choices, grants, requests = users.race_inputs()
    journal.grant(STOCK, 0, dict(uid=uid, **grants[uid]))
    users.exact_reply(journal.call(STOCK, uid, requests[uid]), dict(
        schema="rentgen.expense.quantity/1", document=doc, revision=3, posted=True, line=3, new_milli=choices[uid]))
    return capture(journal, uid, 3, f"{PRIVATE}/original.json")


def inspect(journal, path, raw, uid, count):
    # The input pin is already independently checked against a fixed journal.
    pin = sha(packet(raw, uid, count))
    journal.run("check-backup", path, "0" * 64, error="BACKUP_MISMATCH")
    result = journal.run("check-backup", path, pin)
    cable, socket = {3: (10000 if uid == users.ALICE else 5000, 36000),
                     4: (120000, 40000), 5: (107500, 36000)}[count]
    closing = [dict(sku="CABLE", milli=cable), dict(sku="SOCKET", milli=socket),
               dict(sku="SWITCH", milli=24000), dict(sku="DUCT", milli=75000)]
    assert result == line(dict(schema="rentgen.expense.backup-check/1", backup_sha256=pin,
                              report_sha256=REPORTS[uid][count - 3], warehouse="SKLAD-01",
                              history_schema="rentgen.expense.history/3", entries=count, accepted=count,
                              rejected=0, movements=count * 2, peer_accounts=1, access_included=False,
                              closing=closing))
    return sha(result)


def issue_again(journal, uid):
    # A later cancellation or retry must return the original receipt even
    # after the current revision of the same document changes.
    issue = json.loads((users.FIXTURES / "issue.json").read_bytes())
    request = dict(issue, request_id="AFTER-RETURN", command=dict(issue["command"], expected_revision=4))
    undo = dict(issue, request_id="AFTER-RACE",
                command=dict(op="cancel", document="RN-001", expected_revision=3, lines=[]))
    result = journal.run("apply", STOCK, "-", body=request)
    assert sha(result) == POSTED
    before = users.history_stamp(journal.container, STOCK)
    assert journal.run("apply", STOCK, "-", body=request) == result
    assert sha(journal.run("apply", STOCK, "-", body=undo)) == CANCELLED[uid]
    conflict = dict(request, command=dict(request["command"], expected_revision=5))
    journal.run("apply", STOCK, "-", body=conflict, error="REQUEST_CONFLICT")
    assert users.history_stamp(journal.container, STOCK) == before


def advance(journal, raw, uid, stage):
    move = {"update": 0, "return": 1}[stage]
    node = journal.container
    handoff = restore.replay(node, raw, uid)
    assert sha(line(handoff[2])) == REPORTS[uid][move]
    result, cancellation, accounts = users.transfer_node(node, handoff, move, remap=True)
    assert accounts == list(users.MOVE_UIDS[move]) and sha(line(cancellation)) == CANCELLED[uid]
    assert sha(journal.run("report", STOCK)) == REPORTS[uid][1]
    full = packet(result[0], uid, 4)
    if stage == "update":
        paths = [f"{PRIVATE}/incoming.json", f"{PRIVATE}/exported.json", upgrade.HISTORY, upgrade.POLICY]
        frozen = upgrade.files(node, *paths)
        checks = [inspect(journal, paths[0], raw, uid, 3), inspect(journal, paths[1], full, uid, 4)]
        assert frozen == upgrade.files(node, *paths)
        return full, checks
    assert full == raw
    issue_again(journal, uid)
    return capture(journal, uid, 5, f"{PRIVATE}/issued.json"), []


def receive(node, path, raw):
    cmd = users.command(node, users.OWNER, "sh", "-ecu", 'umask 077; set -C; cat > "$1"', "receive", path)
    assert subprocess.check_output(cmd, input=raw, timeout=users.TIMEOUT) == b""
    assert users.transfer_bytes(node, path, dict(sha256=sha(raw), bytes=len(raw))) == raw


def verify(journal, raw, older, uid):
    node = journal.container
    current, prior = f"{PRIVATE}/current.json", f"{PRIVATE}/prior.json"
    upgrade.guest(node, "chmod", "0700", PRIVATE)
    receive(node, current, raw)
    receive(node, prior, older)
    frozen = upgrade.files(node, current, prior)
    checks = [inspect(journal, prior, older, uid, 4), inspect(journal, current, raw, uid, 5)]
    journal.run("restore", STOCK, current, "0" * 64, error="BACKUP_MISMATCH")
    assert upgrade.guest(node, "ls", "-A", PRIVATE) == ["current.json", "prior.json"]
    assert frozen == upgrade.files(node, current, prior)
    report = journal.run("restore", STOCK, current, sha(raw))
    assert sha(report) == REPORTS[uid][2] and journal.run("report", STOCK) == report
    users.check_directories(node, users.OWNER, "700")
    journal.run("permissions", STOCK, error="NO_ACCESS_POLICY")
    journal.run("serve", STOCK, users.LINK, "1", error="NO_ACCESS_POLICY")
    before = users.history_stamp(node, STOCK)
    journal.run("restore", STOCK, prior, sha(older), error="ALREADY_EXISTS")
    issue_again(journal, uid)
    assert journal.run("report", STOCK) == report and users.history_stamp(node, STOCK) == before
    assert capture(journal, uid, 5, f"{PRIVATE}/roundtrip.json") == raw
    journal.run("permissions", STOCK, error="NO_ACCESS_POLICY")
    assert frozen == upgrade.files(node, current, prior)
    return raw, checks


def exercise(stage, uid, received, cli):
    index = STAGES.index(stage)
    previous = received.get((uid, index + 2))
    with installed(cli) as journal:
        if stage == "seed":
            assert previous is None
            raw, checks = seed(journal, uid), []
        elif stage == "verify":
            raw, checks = verify(journal, previous, received[uid, 4], uid)
        else:
            raw, checks = advance(journal, previous, uid, stage)
        count = min(index + 3, 5)
        report = journal.run("report", STOCK)
        assert sha(report) == REPORTS[uid][count - 3]
        steps = json.loads(report)["trace"]["steps"]
        assert len(steps) == count and steps[-1]["revision"] == count
        closing = {item["sku"]: item["milli"] for item in steps[-1]["balances"]}
    row = dict(case=CASES[uid], input_sha256=sha(previous) if previous else None,
               output_sha256=sha(raw), entries=count, closing_milli=closing,
               report_sha256=sha(report), check_sha256=checks,
               cancel_receipt_sha256=CANCELLED[uid] if index else None,
               issue_receipt_sha256=POSTED if index >= 2 else None)
    return raw, row


def main():
    if not __debug__:
        raise RuntimeError("Assertions required")
    assert len(sys.argv) == 2 and sys.argv[1] in STAGES
    stage = sys.argv[1]
    old = stage in ("seed", "return")
    host = "22.04" if old else "24.04"
    assert Path.cwd() == ROOT and sys.platform == "linux" and os.getuid() != 0 and platform.machine() == "x86_64"
    release = platform.freedesktop_os_release()
    assert release["ID"] == "ubuntu" and release["VERSION_ID"] == host
    env = os.environ
    assert env["HOST_KIND"] == "github-hosted" and env["GITHUB_ACTIONS"] == "true"
    source, run, attempt = env["GITHUB_SHA"], env["GITHUB_RUN_ID"], env["GITHUB_RUN_ATTEMPT"]
    head, tree = subprocess.check_output(["git", "rev-parse", "HEAD", "HEAD^{tree}"], text=True).splitlines()
    assert head == source != PREVIOUS and all(re.fullmatch("[1-9][0-9]*", item) for item in (run, attempt))
    assert env["PRIOR_SOURCE"] == PREVIOUS and env["PRIOR_CLI"] == PRIOR_CLI
    current = env["CURRENT_CLI"]
    assert re.fullmatch("[a-f0-9]{64}", current) and current != PRIOR_CLI
    cli = PRIOR_CLI if old else current
    assert list(users.OUT.iterdir()) == [users.CLI] and upgrade.cli_digest(users.CLI) == cli
    received = incoming(RECEIVED, stage)
    if stage != "verify":
        TARGET.mkdir(mode=0o700)
    records = []
    for uid, label in CASES.items():
        raw, record = exercise(stage, uid, received, cli)
        records.append(record)
        if stage != "verify":
            upgrade.publish(TARGET / f"{label}.json", raw)
            if stage == "return":
                upgrade.publish(TARGET / f"{label}-prior.json", received[uid, 4])
    assert upgrade.cli_digest(users.CLI) == cli and incoming(RECEIVED, stage) == received
    scope = "synthetic-expense-version-rollback"
    summary = dict(schema=1, scope=scope, source=source, tree=tree, run=run, attempt=attempt,
                   stage=stage, ubuntu=host, image=users.IMAGE, cases=records,
                   previous_source=PREVIOUS, previous_cli=PRIOR_CLI, current_cli=current, installed_cli=cli,
                   isolated=True, native_session=False, release_authority=False)
    upgrade.publish(ROOT / "output/rollback.json", line(summary))


if __name__ == "__main__":
    main()
