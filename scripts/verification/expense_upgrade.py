"""Exercise both sides of the first quantity correction on a hosted Linux runner."""

import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import subprocess
import sys


# The workflow uses -I. Load only this adjacent helper, without adding the
# working directory or the previous checkout to the module search path.
spec = importlib.util.spec_from_file_location("expense_users", Path(__file__).with_name("expense_users.py"))
users = importlib.util.module_from_spec(spec)
spec.loader.exec_module(users)

PREVIOUS = "fb8fb4132b10bf5d191af803559473aed2564e1b"
LIVE = users.STOCK
BASE = f"{users.PRIVATE}/before.json"
CURRENT = f"{users.PRIVATE}/after.json"
ROLLBACK = f"{users.PRIVATE}/rollback"
RECOVERY = f"{users.PRIVATE}/recovery"
HISTORY, POLICY = f"{LIVE}/history.json", f"{LIVE}/access.json"
WAREHOUSE, DOCUMENT = "SKLAD-01", "RN-001"
POST = dict(uid=users.ALICE, role="post")
QUANTITY = dict(uid=users.BOB, role="quantity", document=DOCUMENT, document_revision=1, line=3, new_milli=107500)
CHANGE = dict(action="quantity", request_id="LINE-3", document=DOCUMENT, expected_revision=1, line=3, new_milli=107500)
RECEIPT, COMPARISON, SCENARIO = (users.OUT / name for name in (
    "warehouse-upgrade.json", "upgrade-comparison.json", "upgrade-scenario.json"))


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def compact(value):
    return json.dumps(value, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode()


def line(value):
    return compact(value) + b"\n"


def guest(container, *args):
    return subprocess.check_output(users.command(container, users.OWNER, *args),
                                   stdin=subprocess.DEVNULL, timeout=users.TIMEOUT, text=True).splitlines()


def files(container, *paths):
    # Ignore atime. The device, inode and ctime also catch same-content rewrites.
    metadata = guest(container, "stat", "-c", "%u:%g:%a:%h:%s:%d:%i:%z", *paths)
    sums = guest(container, "sha256sum", *paths)
    assert len(metadata) == len(sums) == len(paths)
    assert all(row.startswith(f"{users.OWNER}:{users.GROUP}:600:1:") for row in metadata)
    return metadata, sums


class Journal:
    def __init__(self, container, cli):
        self.container, self.cli = container, cli

    def run(self, *args, body=b"", error=None):
        reply = users.invoke(self.container, users.OWNER, *args, cli=self.cli, body=body)
        if error:
            users.refused(reply, error)
            return
        value = users.success(reply)
        assert reply[1] == line(value), "expected compact JSON and a single LF"
        return reply[1]

    def owner(self, action, *args, stock=LIVE, body=b""):
        return json.loads(self.run(action, stock, *args, body=body))

    def grant(self, stock, previous, *members):
        body = dict(warehouse=WAREHOUSE, members=members)
        expected = dict(schema="rentgen.expense.access/1", warehouse=WAREHOUSE, revision=previous + 1,
                        members=sorted(members, key=lambda m: m["uid"]))
        assert self.owner("access", str(previous), "-", stock=stock, body=body) == expected
        assert self.owner("permissions", stock=stock) == expected

    def call(self, stock, uid, request):
        # Wait for the previous listener to exit before switching executables.
        with users.serve(self.container, 1, stock=stock, cli=self.cli):
            return users.invoke(self.container, uid, "call", users.LINK, str(users.OWNER), "-",
                                cli=self.cli, body=request)


def prepare(old, new, opening, issue):
    assert old.owner("init", "-", body=opening)["scenario"] == opening
    old.grant(LIVE, 0, POST)
    order = dict(action="apply", operation=issue)
    original = old.call(LIVE, users.ALICE, order)
    stored = dict(issue, request_id=f"U{users.ALICE}:STEP-1")
    first = dict(document=DOCUMENT, op="post", revision=1, posted=True, status="OK",
                 movements=[dict(sku="CABLE", delta_milli=-12500), dict(sku="SOCKET", delta_milli=-4000)],
                 balances=[dict(sku="CABLE", milli=107500), dict(sku="SOCKET", milli=36000),
                           dict(sku="SWITCH", milli=24000), dict(sku="DUCT", milli=75000)])
    users.exact_reply(original, users.receipt(stored["request_id"], 1, first))
    report = line(dict(scenario=dict(opening, commands=[issue["command"]]),
                       trace=dict(schema="rentgen.expense.trace/1", warehouse=WAREHOUSE, steps=[first])))
    history = dict(schema="rentgen.expense.history/2", initial=opening, entries=[stored])
    raw = line(dict(schema="rentgen.expense.backup/1", history=history, sha256=digest(compact(history))))
    base = old.owner("backup", BASE)
    assert base == dict(sha256=digest(raw), bytes=len(raw), warehouse=WAREHOUSE, entries=1)
    before = files(old.container, HISTORY, POLICY, BASE)
    assert before[1][-1] == f"{base['sha256']}  {BASE}"
    assert old.run("report", LIVE) == new.run("report", LIVE) == report
    assert old.run("permissions", LIVE) == new.run("permissions", LIVE)
    assert new.call(LIVE, users.ALICE, order) == original
    assert new.owner("backup", f"{users.PRIVATE}/shared.json") == base
    assert files(old.container, HISTORY, POLICY, BASE) == before
    return base, stored, report, original


def upgrade(old, new, opening, stored, report):
    # A policy containing quantity becomes unreadable to the previous CLI
    # before history changes. Owner-only reads still see the old prefix.
    original = users.history_stamp(old.container, LIVE)
    new.grant(LIVE, 1, QUANTITY)
    before = files(old.container, HISTORY, POLICY, BASE)
    old.run("permissions", LIVE, error="CORRUPT_ACCESS")
    old.run("serve", LIVE, users.LINK, "1", error="CORRUPT_ACCESS")
    assert old.run("report", LIVE) == new.run("report", LIVE) == report
    assert files(old.container, HISTORY, POLICY, BASE) == before
    assert users.history_stamp(old.container, LIVE) == original

    done = new.call(LIVE, users.BOB, CHANGE)
    users.exact_reply(done, dict(schema="rentgen.expense.quantity/1", document=DOCUMENT, revision=3,
                                 posted=True, line=3, new_milli=107500))
    current = new.owner("backup", CURRENT)
    final, closing = users.quantity_history(new.owner, LIVE, opening, stored, CHANGE, current)
    assert final["trace"]["steps"][0] == json.loads(report)["trace"]["steps"][0]
    scenario = new.run("export", LIVE)
    assert scenario == line(final["scenario"])
    return current, final, closing, done, scenario


def refuse_downgrade(old, base, current):
    # Start with an unused ID and vacant destinations. Then vary just the
    # backup at LIVE to exercise validation before destination creation.
    operation = dict(warehouse=WAREHOUSE, request_id="FRESH",
                     command=dict(op="post", document="RN-002", expected_revision=0,
                                  lines=[dict(sku="DUCT", milli=1000)]))
    directories = ("stat", "-c", "%d:%i:%z", users.PRIVATE, LIVE, users.LINK)
    frozen = guest(old.container, *directories)
    names = guest(old.container, "ls", "-A1", users.PRIVATE)
    for action in ("report", "permissions"):
        old.run(action, LIVE, error="CORRUPT_HISTORY")
    old.run("serve", LIVE, users.LINK, "1", error="CORRUPT_HISTORY")
    old.run("apply", LIVE, "-", body=operation, error="CORRUPT_HISTORY")
    old.run("access", LIVE, "2", "-", body=dict(warehouse=WAREHOUSE, members=[POST]), error="CORRUPT_HISTORY")
    old.run("backup", LIVE, f"{users.PRIVATE}/unsupported.json", error="CORRUPT_HISTORY")
    old.run("restore", ROLLBACK, CURRENT, current, error="CORRUPT_BACKUP")
    old.run("compare-backups", BASE, base, CURRENT, current, error="CORRUPT_BACKUP")
    old.run("restore", LIVE, CURRENT, current, error="CORRUPT_BACKUP")
    old.run("restore", LIVE, BASE, base, error="ALREADY_EXISTS")
    assert guest(old.container, *directories) == frozen
    assert guest(old.container, "ls", "-A1", users.PRIVATE) == names


def compare(new, base, current):
    stock = [("CABLE", 107500, 115000, 12500, 5000), ("SOCKET", 36000, 4000, 4000, 36000),
             ("SWITCH", 24000, 0, 0, 24000), ("DUCT", 75000, 0, 0, 75000)]
    movements = [
        dict(step=step, document=DOCUMENT, revision=step, op=op, sku=sku, delta_milli=delta, reverses_step=reverse)
        for step, op, sku, delta, reverse in [
            (2, "cancel", "CABLE", 12500, 1), (2, "cancel", "SOCKET", 4000, 1),
            (3, "post", "CABLE", -115000, None), (3, "post", "SOCKET", -4000, None)]]
    register = dict(schema="rentgen.expense.register/1", warehouse=WAREHOUSE, after=1, through=3,
                    opening_count=4, posted=1, cancelled=1, rejected=0,
                    balances=[dict(sku=sku, opening_milli=start, issued_milli=issued,
                                   returned_milli=returned, closing_milli=end)
                              for sku, start, issued, returned, end in stock], movements=movements)
    assert new.run("register", LIVE, "1", "3") == line(register)
    expected = dict(schema="rentgen.expense.backup-comparison/1", warehouse=WAREHOUSE,
                    base_sha256=base, current_sha256=current, base_entries=1, current_entries=3, status="extended",
                    missing=[dict(step=2, document=DOCUMENT, op="cancel", revision=2, status="OK", posted=False),
                             dict(step=3, document=DOCUMENT, op="post", revision=3, status="OK", posted=True)],
                    register=register)
    raw = new.run("compare-backups", BASE, base, CURRENT, current)
    assert raw == line(expected)
    new.run("compare-backups", CURRENT, current, BASE, base, error="BACKUP_REVERSED")
    new.run("compare-backups", BASE, current, CURRENT, current, error="BACKUP_MISMATCH")
    new.run("compare-backups", BASE, base, CURRENT, base, error="BACKUP_MISMATCH")
    return raw


def restore(client, stock, saved, backup, report, retries):
    assert client.run("restore", stock, saved, backup["sha256"]) == report
    client.run("permissions", stock, error="NO_ACCESS_POLICY")
    client.run("serve", stock, users.LINK, "1", error="NO_ACCESS_POLICY")
    client.grant(stock, 0, *(grant for grant, _, _ in retries))
    frozen = files(client.container, f"{stock}/history.json", f"{stock}/access.json")
    for grant, request, reply in retries:
        assert client.call(stock, grant["uid"], request) == reply
    assert files(client.container, f"{stock}/history.json", f"{stock}/access.json") == frozen
    assert client.run("report", stock) == report
    regenerated = f"{stock}.json"
    assert client.owner("backup", regenerated, stock=stock) == backup
    pin, count = backup["sha256"], backup["entries"]
    assert client.run("compare-backups", saved, pin, regenerated, pin) == line(dict(
        schema="rentgen.expense.backup-comparison/1", warehouse=WAREHOUSE, base_sha256=pin, current_sha256=pin,
        base_entries=count, current_entries=count, status="identical", missing=[], register=None))


def exercise(container):
    old, new = Journal(container, users.GUEST_PREVIOUS), Journal(container, users.GUEST_CLI)
    guest(container, "chmod", "0700", users.PRIVATE)
    opening = json.loads((users.FIXTURES / "opening.json").read_bytes())
    issue = json.loads((users.FIXTURES / "issue.json").read_bytes())
    # Only the fixed public fixture may enter the exported scenario.
    assert opening == dict(schema="rentgen.expense/1", warehouse=WAREHOUSE, commands=[], opening=[
        dict(sku="CABLE", milli=120000), dict(sku="SOCKET", milli=40000),
        dict(sku="SWITCH", milli=24000), dict(sku="DUCT", milli=75000)])
    assert issue == dict(warehouse=WAREHOUSE, request_id="STEP-1", command=dict(
        op="post", document=DOCUMENT, expected_revision=0,
        lines=[dict(sku="SOCKET", milli=4000), dict(sku="CABLE", milli=7500), dict(sku="CABLE", milli=5000)]))
    base, stored, report, original = prepare(old, new, opening, issue)
    base_files = files(container, BASE)
    current, final, closing, done, scenario = upgrade(old, new, opening, stored, report)
    assert files(container, BASE) == base_files
    protected = (HISTORY, POLICY, BASE, CURRENT)
    frozen = files(container, *protected)
    assert frozen[1][-2:] == [f"{base['sha256']}  {BASE}", f"{current['sha256']}  {CURRENT}"]
    refuse_downgrade(old, base["sha256"], current["sha256"])
    assert files(container, *protected) == frozen
    comparison = compare(new, base["sha256"], current["sha256"])
    assert files(container, *protected) == frozen
    retry = (POST, dict(action="apply", operation=issue), original)
    restore(old, ROLLBACK, BASE, base, report, [retry])
    restore(new, RECOVERY, CURRENT, current, line(final), [retry, (QUANTITY, CHANGE, done)])
    assert old.run("report", ROLLBACK) == report
    assert new.run("report", LIVE) == line(final)
    assert files(container, *protected) == frozen
    return scenario, comparison, closing


def cli_digest(path):
    assert path.is_absolute() and path.resolve(strict=True) == path and path.is_file()
    assert not any(c in str(path) for c in ',\r\n"') and os.access(path, os.X_OK)
    assert 0 < path.stat().st_size <= 64 * 1024 * 1024
    return digest(path.read_bytes())


def publish(path, raw):
    pin = digest(raw)
    with path.open("xb") as stream:
        stream.write(raw)
    assert digest(path.read_bytes()) == pin
    return pin


def main():
    env = os.environ
    assert sys.platform == "linux" and os.geteuid() != 0 and Path.cwd() == users.ROOT
    assert env["GITHUB_ACTIONS"] == "true" and env["RUNNER_ENVIRONMENT"] == "github-hosted"
    source, run, attempt = env["GITHUB_SHA"], env["GITHUB_RUN_ID"], env["GITHUB_RUN_ATTEMPT"]
    assert re.fullmatch("[0-9a-f]{40}", source) and source != PREVIOUS and env["EXPENSE_PREVIOUS_SHA"] == PREVIOUS
    assert all(re.fullmatch("[1-9][0-9]*", item) for item in (run, attempt))
    assert subprocess.check_output(["git", "rev-parse", "HEAD"], timeout=users.TIMEOUT) == source.encode() + b"\n"
    assert not any(os.path.lexists(path) for path in (RECEIPT, COMPARISON, SCENARIO))
    old = Path(env["EXPENSE_PREVIOUS_CLI"])
    previous, current = cli_digest(old), cli_digest(users.CLI)
    assert previous == env["EXPENSE_PREVIOUS_CLI_SHA256"] and current == env["EXPENSE_CURRENT_CLI_SHA256"]
    assert previous != current
    with users.sandbox(previous_cli=old) as container:
        assert guest(container, "sha256sum", users.GUEST_PREVIOUS, users.GUEST_CLI) == [
            f"{previous}  {users.GUEST_PREVIOUS}", f"{current}  {users.GUEST_CLI}"]
        scenario, comparison, closing = exercise(container)
    assert (cli_digest(old), cli_digest(users.CLI)) == (previous, current)
    controls = dict(v2_shared=True, v2_retry_identical=True, old_policy_refused=True, v2_read_after_grant=True,
                    v3_pair=True, old_history_refused=True, old_write_refused=True, old_backup_refused=True,
                    old_restore_refused=True, old_compare_refused=True, replacement_refused=True,
                    register_matched=True, comparison_matched=True, reverse_refused=True, pin_refused=True,
                    policy_absent=True, old_restore_identical=True, new_restore_identical=True,
                    restored_retries_identical=True, backups_unchanged=True, source_unchanged=True)
    result = json.loads(comparison)
    record = dict(schema=1, scope="synthetic-expense-upgrade-linux", source=source, run=run, attempt=attempt,
                  previous_source=PREVIOUS, previous_cli=previous, cli=current, image=users.IMAGE, native_session=False,
                  base_entries=result["base_entries"], current_entries=result["current_entries"],
                  base_sha256=result["base_sha256"], current_sha256=result["current_sha256"],
                  scenario_sha256=publish(SCENARIO, scenario), comparison_sha256=publish(COMPARISON, comparison),
                  missing_steps=[row["step"] for row in result["missing"]],
                  reversals=[[m["step"], m["reverses_step"]] for m in result["register"]["movements"]
                             if m["reverses_step"] is not None], closing_milli=closing, controls=controls)
    publish(RECEIPT, json.dumps(record, indent=2).encode() + b"\n")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Assertions are required")
    main()
