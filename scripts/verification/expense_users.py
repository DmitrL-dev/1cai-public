"""Exercise the release CLI under three Linux UIDs on a disposable warehouse."""

from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import select
import subprocess
from threading import Barrier
import time
from uuid import uuid4


ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "output/expense"
CLI = OUT / "rentgen-expense"
FIXTURES = ROOT / "rust/posting-core/fixtures"
IMAGE = "ubuntu@sha256:541f4bc68ba6724c7bbf055e3f8e9fd1be134f690a5521a22e7904249ed82f09"
OWNER, ALICE, BOB, GROUP = 22101, 22102, 22103, 22200
STOCK, LINK = "/box/stock", "/box/link"
TIMEOUT = 15


def command(container, uid, *args):
    return ["docker", "exec", "--user", f"{uid}:{GROUP}", "-i", container, *args]


@contextmanager
def sandbox():
    # Only the executable crosses the mount boundary. The finite lifetime and
    # --rm also cover an interrupted runner that cannot reach the finally block.
    container = subprocess.check_output([
        "docker", "run", "--detach", "--rm", "--pull=never", "--name", f"expense-users-{uuid4().hex}",
        "--user", f"{OWNER}:{GROUP}", "--network=none", "--cap-drop=ALL",
        "--security-opt=no-new-privileges", "--read-only",
        "--tmpfs", "/box:rw,nosuid,nodev,noexec,mode=1777,size=16m",
        "--mount", f"type=bind,src={CLI},dst=/rentgen-expense,readonly",
        IMAGE, "sleep", "300",
    ], timeout=30, text=True).strip()
    assert re.fullmatch("[0-9a-f]{64}", container)
    try:
        subprocess.run(command(container, OWNER, "mkdir", "-m", "0710", LINK),
                       stdin=subprocess.DEVNULL, check=True, timeout=TIMEOUT)
        yield container
    finally:
        subprocess.run(["docker", "rm", "--force", container], stdout=subprocess.DEVNULL,
                       check=True, timeout=30)


@contextmanager
def journal(container, uid, *args):
    with subprocess.Popen(command(container, uid, "/rentgen-expense", "journal", *args),
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
        try:
            yield proc
        finally:
            if proc.poll() is None:
                proc.kill()


def invoke(container, uid, *args, body=b"", together=None):
    data = body if isinstance(body, bytes) else json.dumps(body).encode()
    with journal(container, uid, *args) as proc:
        if together is not None:
            together.wait(timeout=TIMEOUT)
        out, err = proc.communicate(data, timeout=TIMEOUT)
        return proc.returncode, out, err


@contextmanager
def serve(container, count, *, stock=STOCK):
    with journal(container, OWNER, "serve", stock, LINK, str(count)) as proc:
        deadline = time.monotonic() + TIMEOUT
        ready = b""
        while ready != b"READY\n":
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not select.select([proc.stdout], [], [], remaining)[0]:
                raise TimeoutError("journal serve did not become ready")
            part = os.read(proc.stdout.fileno(), 6 - len(ready))
            if not part:
                _, err = proc.communicate(timeout=TIMEOUT)
                raise AssertionError(("journal serve exited before READY", proc.returncode, err[:80]))
            ready += part
            assert b"READY\n".startswith(ready), "invalid journal serve greeting"
        yield
        out, err = proc.communicate(timeout=TIMEOUT)
        assert (proc.returncode, out, err) == (0, b"", b""), (proc.returncode, err[:80])


def success(reply):
    code, out, err = reply
    assert code == 0 and not err and out.endswith(b"\n") and out.count(b"\n") == 1, (code, err[:80])
    return json.loads(out)


def refused(reply, code="ACCESS_DENIED"):
    assert reply == (2, b"", code.encode("ascii") + b"\n"), (code, reply[0], reply[2][:80])


def receipt(request_id, position, step):
    return dict(schema="rentgen.expense.receipt/1", request_id=request_id, position=position, step=step)


def exercise(container):
    opening = json.loads((FIXTURES / "opening.json").read_bytes())
    issue = json.loads((FIXTURES / "issue.json").read_bytes())
    change = json.loads((FIXTURES / "correction.json").read_bytes())
    warehouse = opening["warehouse"]
    report, attest = {"action": "report"}, {"action": "attest"}
    order = dict(action="apply", operation=dict(issue, request_id="ORDER"))
    revisions = []

    def owner(action, *args, body=b"", stock=STOCK):
        return success(invoke(container, OWNER, action, stock, *args, body=body))

    def call(uid, request, together=None):
        return invoke(container, uid, "call", LINK, str(OWNER), "-", body=request, together=together)

    def access(previous, roles, *, uid=OWNER, error=None, stock=STOCK):
        members = [dict(uid=key, role=role) for key, role in roles.items()]
        policy = dict(warehouse=warehouse, members=members)
        result = invoke(container, uid, "access", stock, str(previous), "-", body=policy)
        if error:
            refused(result, error)
            return
        actual = success(result)
        assert actual == dict(schema="rentgen.expense.access/1", warehouse=warehouse,
                              revision=previous + 1, members=sorted(members, key=lambda m: m["uid"]))
        if stock == STOCK:
            revisions.append(actual["revision"])
        return actual

    initial = owner("init", "-", body=opening)
    assert initial["scenario"] == opening and not initial["trace"]["steps"]
    access(0, {BOB: "read", ALICE: "post"})
    access(0, {BOB: "post"}, error="STALE_ACCESS")
    access(1, {BOB: "admin"}, error="INVALID_ACCESS")
    access(1, {BOB: "post"}, uid=BOB, error="UNSAFE_JOURNAL")
    for uid in (ALICE, BOB):
        refused(invoke(container, uid, "report", STOCK), "UNSAFE_JOURNAL")

    # Verify read access and both write restrictions against the same base.
    with serve(container, 10):
        assert success(call(BOB, report)) == initial
        refused(call(BOB, order))
        refused(call(ALICE, dict(order, uid=BOB)), "INVALID_REQUEST")
        original = call(ALICE, order)
        before = owner("report")
        assert before["scenario"] == dict(opening, commands=[issue["command"]])
        first, = before["trace"]["steps"]
        assert success(original) == receipt("U22102:ORDER", 1, first)
        assert first["balances"][0] == dict(sku="CABLE", milli=107500)
        proof = success(call(BOB, attest))
        assert proof == owner("attest")
        base = proof["scenario_sha256"]
        fix = dict(action="correct", request_id="FIX", base_sha256=base, change=change)
        refused(call(BOB, fix))
        too_much = dict(change, lines=[dict(sku="CABLE", milli=121000), *change["lines"][1:]])
        refused(call(ALICE, dict(fix, change=too_much)), "INSUFFICIENT_STOCK")
        assert success(call(BOB, report)) == owner("report") == before
        fixed = call(ALICE, fix)
        corrected = owner("report")
        after = success(call(ALICE, attest))
        assert after == owner("attest") and after["scenario_sha256"] != base

    steps = corrected["trace"]["steps"]
    prefix = [
        issue["command"],
        dict(op="cancel", document="RN-001", expected_revision=1, lines=[]),
        dict(op="post", document="RN-001", expected_revision=2, lines=change["lines"]),
    ]
    assert corrected["scenario"] == dict(opening, commands=prefix)
    assert [(s["document"], s["op"], s["revision"], s["posted"], s["status"]) for s in steps] == [
        ("RN-001", "post", 1, True, "OK"), ("RN-001", "cancel", 2, False, "OK"),
        ("RN-001", "post", 3, True, "OK"),
    ]
    assert steps[0] == first and steps[1]["balances"] == opening["opening"]
    assert [b["milli"] for b in steps[2]["balances"]] == [5000, 36000, 24000, 75000]
    assert success(fixed) == dict(
        schema="rentgen.expense.correction/1", request_id="U22102:FIX", base_sha256=base,
        scenario_sha256=after["scenario_sha256"], cancel=receipt("U22102:FIX-C", 2, steps[1]),
        post=receipt("U22102:FIX-P", 3, steps[2]),
    )

    # Release both stdin streams together. Either UID may win the last five metres.
    requests = {}
    for uid, document in ((ALICE, "RN-002"), (BOB, "RN-003")):
        post = dict(op="post", document=document, expected_revision=0, lines=[dict(sku="CABLE", milli=5000)])
        requests[uid] = dict(action="apply", operation=dict(warehouse=warehouse, request_id="LAST", command=post))
    with serve(container, 15):
        assert success(call(BOB, report)) == corrected
        access(1, {BOB: "post", ALICE: "post"})
        together = Barrier(2)
        with ThreadPoolExecutor(max_workers=2) as pool:
            jobs = {uid: pool.submit(call, uid, request, together) for uid, request in requests.items()}
            replies = {uid: job.result() for uid, job in jobs.items()}
        results = {uid: success(reply) for uid, reply in replies.items()}
        ordered = sorted(results, key=lambda uid: results[uid]["position"])
        final = owner("report")
        tail = final["trace"]["steps"][3:]
        assert final["trace"]["steps"] == steps + [results[uid]["step"] for uid in ordered]
        commands = prefix + [requests[uid]["operation"]["command"] for uid in ordered]
        assert final["scenario"] == dict(opening, commands=commands)
        assert [(s["status"], s["revision"], s["posted"]) for s in tail] == [
            ("OK", 1, True), ("INSUFFICIENT_STOCK", 0, False)]
        assert tail[0]["movements"] == [dict(sku="CABLE", delta_milli=-5000)] and not tail[1]["movements"]
        closing = [dict(sku="CABLE", milli=0), *steps[2]["balances"][1:]]
        assert tail[0]["balances"] == tail[1]["balances"] == closing
        for i, uid in enumerate(ordered):
            assert results[uid] == receipt(f"U{uid}:LAST", i + 4, tail[i])
            assert call(uid, requests[uid]) == replies[uid]
        assert call(ALICE, order) == original and call(ALICE, fix) == fixed

        # Revoke on this live listener. Even malformed input and old receipts
        # must hit the new access policy before parsing or replay.
        access(2, {BOB: "post"})
        for request in (b"{", report, order, fix):
            refused(call(ALICE, request))
        assert success(call(BOB, report)) == final
        original_policy = access(3, {BOB: "post", ALICE: "read"})
        assert success(call(ALICE, report)) == final
        refused(call(ALICE, order))
        refused(call(ALICE, fix))

    with serve(container, 4):
        assert success(call(ALICE, report)) == final
        refused(call(ALICE, requests[ALICE]))
        assert call(BOB, requests[BOB]) == replies[BOB]
        assert success(call(BOB, attest)) == owner("attest")
    assert owner("report") == final
    register = owner("register", "0", "5")
    assert (register["posted"], register["cancelled"], register["rejected"]) == (3, 1, 1)
    assert register["balances"][0] == dict(sku="CABLE", opening_milli=120000, issued_milli=132500,
                                           returned_milli=12500, closing_milli=0)

    # Restore the journal to a fresh directory. The owner must explicitly
    # authorize local users again before serving even the original receipts.
    saved, restored = "/box/warehouse.json", "/box/restored"
    assert owner("permissions") == original_policy
    backup = owner("backup", saved)
    assert backup["entries"] == 5 and backup["warehouse"] == warehouse
    assert re.fullmatch("[0-9a-f]{64}", backup["sha256"])
    assert owner("restore", saved, backup["sha256"], stock=restored) == final
    refused(invoke(container, OWNER, "permissions", restored), "NO_ACCESS_POLICY")
    refused(invoke(container, OWNER, "serve", restored, LINK, "1"), "NO_ACCESS_POLICY")
    new_policy = access(0, {BOB: "post", ALICE: "post"}, stock=restored)
    assert owner("permissions", stock=restored) == new_policy
    with serve(container, 5, stock=restored):
        assert call(ALICE, order) == original
        assert call(ALICE, fix) == fixed
        for uid in (ALICE, BOB):
            assert call(uid, requests[uid]) == replies[uid]
        assert success(call(BOB, report)) == final
    assert owner("report", stock=restored) == final
    assert owner("backup", "/box/replayed.json", stock=restored) == backup
    assert owner("permissions") == original_policy
    return dict(
        access_revisions=revisions, stale_access_refused=True, direct_access_refused=True,
        forged_uid_refused=True, read_only_enforced=True, live_revocation=True, read_regrant=True,
        correction=dict(rejected_milli=121000, posted_milli=115000, revision=steps[2]["revision"]),
        contention=[dict(request_id=results[uid]["request_id"], position=results[uid]["position"],
                         status=results[uid]["step"]["status"]) for uid in ordered],
        closing_cable_milli=tail[-1]["balances"][0]["milli"], retries_identical=True,
        reopened=True, owner_steps=len(final["trace"]["steps"]),
        recovery=dict(entries=backup["entries"], restored=True, policy_absent=True,
                      serve_without_policy_refused=True, new_policy_revision=new_policy["revision"],
                      both_uid_retries_identical=True, correction_retry_identical=True,
                      backup_digest_matched=True, original_policy_unchanged=True),
    )


def main():
    source = os.environ["GITHUB_SHA"]
    run, attempt = os.environ["GITHUB_RUN_ID"], os.environ["GITHUB_RUN_ATTEMPT"]
    assert source == subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    assert all(re.fullmatch("[1-9][0-9]*", value) for value in (run, attempt))
    assert CLI.is_file() and not CLI.is_symlink()
    digest = hashlib.sha256(CLI.read_bytes()).hexdigest()
    with sandbox() as container:
        controls = exercise(container)
    assert hashlib.sha256(CLI.read_bytes()).hexdigest() == digest
    record = dict(schema=1, source=source, run=run, attempt=attempt, cli=digest, image=IMAGE,
                  scope="synthetic-linux-warehouse-users", controls=controls, native_session=False)
    with (OUT / "warehouse-users.json").open("x", encoding="utf-8") as handle:
        json.dump(record, handle, indent=2)
        handle.write("\n")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Assertions are required")
    main()
