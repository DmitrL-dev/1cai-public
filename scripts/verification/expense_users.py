"""Exercise the release CLI under three Linux UIDs on a disposable warehouse."""

from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack, contextmanager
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
PEER_CUT = OUT / "peer-cut"
GUEST_CLI, GUEST_PREVIOUS = "/rentgen-expense", "/rentgen-expense-previous"
FIXTURES = ROOT / "rust/posting-core/fixtures"
IMAGE = "ubuntu@sha256:541f4bc68ba6724c7bbf055e3f8e9fd1be134f690a5521a22e7904249ed82f09"
OWNER, ALICE, BOB, GROUP = 22101, 22102, 22103, 22200
PRIVATE, LINK = "/box/private", "/box/link"
STOCK = f"{PRIVATE}/stock"
TIMEOUT = 15


def command(container, uid, *args):
    return ["docker", "exec", "--user", f"{uid}:{GROUP}", "-i", container, *args]


def check_directories(container, uid, parent_mode):
    paths = (PRIVATE, STOCK, LINK)
    meta = subprocess.check_output(command(container, uid, "stat", "-c", "%u:%g:%a", *paths),
                                   stdin=subprocess.DEVNULL, timeout=TIMEOUT)
    expected = [f"{OWNER}:{GROUP}:{mode}".encode() for mode in (parent_mode, "700", "710")]
    assert meta.splitlines() == expected, "unexpected directory UID, GID or permissions"


@contextmanager
def sandbox(*, previous_cli=None, cli_only=False):
    # Only the required executables cross the mount boundary. The finite lifetime and
    # --rm also cover an interrupted runner that cannot reach the finally block.
    second, guest = (PEER_CUT, "/peer-cut") if previous_cli is None else (previous_cli, GUEST_PREVIOUS)
    assert not (cli_only and previous_cli is not None)
    extra = [] if cli_only else ["--mount", f"type=bind,src={second},dst={guest},readonly"]
    container = subprocess.check_output([
        "docker", "run", "--detach", "--rm", "--pull=never", "--name", f"expense-users-{uuid4().hex}",
        "--user", f"{OWNER}:{GROUP}", "--network=none", "--cap-drop=ALL",
        "--security-opt=no-new-privileges", "--read-only",
        "--tmpfs", "/box:rw,nosuid,nodev,noexec,mode=1777,size=16m",
        "--mount", f"type=bind,src={CLI},dst={GUEST_CLI},readonly",
        *extra, IMAGE, "sleep", "300",
    ], timeout=30, text=True).strip()
    assert re.fullmatch("[0-9a-f]{64}", container)
    try:
        # Temporarily allow traversal to exercise the journal's own 0700 mode.
        # The channel keeps 0710 once the private parent is sealed.
        subprocess.run(command(container, OWNER, "mkdir", "-m", "0710", PRIVATE, LINK),
                       stdin=subprocess.DEVNULL, check=True, timeout=TIMEOUT)
        yield container
    finally:
        subprocess.run(["docker", "rm", "--force", container], stdout=subprocess.DEVNULL,
                       check=True, timeout=30)


@contextmanager
def child(container, uid, *args):
    with subprocess.Popen(command(container, uid, *args),
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
        try:
            yield proc
        finally:
            if proc.poll() is None:
                proc.kill()


def invoke(container, uid, *args, body=b"", cli=GUEST_CLI):
    data = body if isinstance(body, bytes) else json.dumps(body).encode()
    with child(container, uid, cli, "journal", *args) as proc:
        out, err = proc.communicate(data, timeout=TIMEOUT)
        return proc.returncode, out, err


def wait_marker(proc, marker, *, deadline=None):
    if deadline is None:
        deadline = time.monotonic() + TIMEOUT
    ready = b""
    while ready != marker:
        remaining = deadline - time.monotonic()
        if remaining <= 0 or not select.select([proc.stdout], [], [], remaining)[0]:
            raise TimeoutError(f"missing marker {marker!r}")
        part = os.read(proc.stdout.fileno(), len(marker) - len(ready))
        if not part:
            _, err = proc.communicate(timeout=TIMEOUT)
            raise AssertionError(("exited before marker", marker, proc.returncode, err[:80]))
        ready += part
        assert marker.startswith(ready), "invalid synchronization marker"


@contextmanager
def synchronized(container, uid, marker, *args, release=None):
    with child(container, uid, *args) as proc:
        wait_marker(proc, marker)
        yield
        out, err = proc.communicate(release, timeout=TIMEOUT)
        assert (proc.returncode, out, err) == (0, b"", b""), (proc.returncode, err[:80])


def serve(container, count, *, stock=STOCK, cli=GUEST_CLI, link=LINK):
    return synchronized(container, OWNER, b"READY\n", cli, "journal",
                        "serve", stock, link, str(count))


def cut(container, mode):
    return synchronized(container, ALICE, b"CUT\n", "/peer-cut", mode, release=b"+")


def contender(container, uid, together):
    with child(container, uid, "/peer-cut", "race") as proc:
        wait_marker(proc, b"CONNECTED\n")
        # The listener gives the first connection five seconds to deliver EOF.
        # Both complete requests are in the socket buffers before either '+'.
        together.wait(timeout=3)
        out, err = proc.communicate(b"+", timeout=TIMEOUT)
        assert proc.returncode == 0 and not err, (proc.returncode, err[:80])
        # Remove only the server's envelope. Compare the original inner bytes
        # to a fresh journal call under this UID after the competing writes.
        assert out.startswith(b'{"ok":{') and out.endswith(b'}}\n')
        return 0, out[len(b'{"ok":'):-2] + b"\n", err


def reply_bytes(expected):
    # journal call prints a serde_json::Value with ordered object keys.
    return json.dumps(expected, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode()


def exact_reply(reply, expected):
    assert reply == (0, reply_bytes(expected) + b"\n", b""), "unexpected channel reply"


def success(reply):
    code, out, err = reply
    assert code == 0 and not err and out.endswith(b"\n") and out.count(b"\n") == 1, (code, err[:80])
    return json.loads(out)


def refused(reply, code="ACCESS_DENIED"):
    assert reply == (2, b"", code.encode("ascii") + b"\n"), (code, reply[0], reply[2][:80])


def receipt(request_id, position, step):
    return dict(schema="rentgen.expense.receipt/1", request_id=request_id, position=position, step=step)


def contend(container, owner, stock, corrected, requests):
    """Both peers must finish sending before either permits dispatch."""
    together = Barrier(2)
    with ThreadPoolExecutor(max_workers=2) as pool:
        jobs = {uid: pool.submit(contender, container, uid, together) for uid in requests}
        replies = {uid: job.result() for uid, job in jobs.items()}
    ordered = sorted(replies, key=lambda uid: success(replies[uid])["position"])
    commands = [requests[uid]["operation"]["command"] for uid in ordered]
    closing = [dict(sku="CABLE", milli=0), *corrected["trace"]["steps"][2]["balances"][1:]]
    tail = [
        dict(document=commands[0]["document"], op="post", revision=1, posted=True, status="OK",
             movements=[dict(sku="CABLE", delta_milli=-5000)], balances=closing),
        dict(document=commands[1]["document"], op="post", revision=0, posted=False,
             status="INSUFFICIENT_STOCK", movements=[], balances=closing),
    ]
    for index, uid in enumerate(ordered):
        exact_reply(replies[uid], receipt(f"U{uid}:LAST", index + 4, tail[index]))
    scenario, trace = corrected["scenario"], corrected["trace"]
    final = owner("report", stock=stock)
    assert final == dict(scenario=dict(scenario, commands=scenario["commands"] + commands),
                         trace=dict(trace, steps=trace["steps"] + tail))
    return final, {uid: replies[uid] for uid in ordered}


def resume_contention(container, owner, call, access, requests, corrected, base_copy, source_copy):
    """Restore three entries, post twice, then restore the resulting five entries."""
    stock, restored = f"{PRIVATE}/resumed", f"{PRIVATE}/resumed-restored"
    base_file, base = base_copy
    source_file, source = source_copy

    def restore(path, saved, backup, expected):
        assert owner("restore", saved, backup["sha256"], stock=path) == expected
        refused(invoke(container, OWNER, "permissions", path), "NO_ACCESS_POLICY")
        refused(invoke(container, OWNER, "serve", path, LINK, "1"), "NO_ACCESS_POLICY")
        policy = access(0, {ALICE: "post", BOB: "post"}, stock=path)
        assert owner("permissions", stock=path) == policy

    def retry(path):
        with serve(container, 2, stock=path):
            for uid in replies:
                assert call(uid, requests[uid]) == replies[uid]
        assert owner("backup", f"{path}-retried.json", stock=path) == backup

    def checksums(*paths):
        return subprocess.check_output(command(container, OWNER, "sha256sum", *paths),
                                       stdin=subprocess.DEVNULL, timeout=TIMEOUT, text=True).splitlines()

    original = (f"{STOCK}/history.json", f"{STOCK}/access.json")
    frozen = checksums(*original)
    restore(stock, base_file, base, corrected)
    with serve(container, 2, stock=stock):
        # LAST is new for both UIDs here. The earlier race may have had a different winner.
        final, replies = contend(container, owner, stock, corrected, requests)
    saved = f"{PRIVATE}/resumed.json"
    backup = owner("backup", saved, stock=stock)
    assert backup["entries"] == 5 and backup["warehouse"] == base["warehouse"]
    retry(stock)
    restore(restored, saved, backup, final)
    retry(restored)
    copies = {base_file: base, source_file: source, saved: backup}
    modes = subprocess.check_output(command(container, OWNER, "stat", "-c", "%u:%g:%a:%h:%s", *copies),
                                    stdin=subprocess.DEVNULL, timeout=TIMEOUT, text=True)
    assert modes.splitlines() == [f"{OWNER}:{GROUP}:600:1:{summary['bytes']}" for summary in copies.values()]
    assert checksums(*original, *copies) == frozen + [
        f"{summary['sha256']}  {path}" for path, summary in copies.items()]
    tail = final["trace"]["steps"][3:]
    return dict(base_entries=base["entries"], entries=backup["entries"], connected_before_eof=len(replies),
                posted=sum(s["posted"] for s in tail), refused=sum(s["status"] == "INSUFFICIENT_STOCK" for s in tail),
                closing_milli=tail[-1]["balances"][0]["milli"], policy_absent=True, restart_retries_identical=True,
                restored_retries_identical=True, backup_unchanged=True, source_unchanged=True)


def turnover(columns):
    request = dict(schema="rentgen.expense.query/1", after=0, through=1,
                   text=f"ВЫБРАТЬ {columns} ИЗ Обороты ГДЕ Товар = &Товар", parameters={"Товар": "CABLE"})
    return dict(action="query", request=json.dumps(request, ensure_ascii=False))


def warehouse_actions(warehouse, document, base, change):
    # Each request is valid for this snapshot. Even an ordinary apply that
    # cancels the very same document requires unrestricted posting rights.
    return [
        dict(action="report"), dict(action="attest"), turnover("Расход"),
        dict(action="apply", operation=dict(warehouse=warehouse, request_id="UNDO",
             command=dict(op="cancel", document=document, expected_revision=1, lines=[]))),
        dict(action="correct", request_id="EDIT", base_sha256=base, change=change),
    ]


def document_access(container, owner, call, access, opening, issue, change):
    """Use a separate history so the contention, recovery and delta proofs stay unchanged."""
    stock, restored = f"{PRIVATE}/documents", f"{PRIVATE}/documents-restored"
    warehouse = opening["warehouse"]
    first, second = "RN-001", "RN-002"
    one, two = (dict(action="print", document=name) for name in (first, second))
    missing = dict(action="print", document="RN-404")
    # Exact wire equality protects both the repeated original lines and the
    # absence of warehouse-wide hashes, positions, balances or other documents.
    first_form = dict(schema="rentgen.expense.document/1", warehouse=warehouse,
                      document=first, revision=1, lines=issue["command"]["lines"],
                      totals=[dict(sku="CABLE", milli=12500), dict(sku="SOCKET", milli=4000)])
    lines = [dict(sku="SWITCH", milli=2321), dict(sku="DUCT", milli=3210)]
    second_form = dict(first_form, document=second, lines=lines, totals=lines[::-1])
    amended = [dict(sku="DUCT", milli=1234)]
    current = dict(second_form, revision=3, lines=amended, totals=amended)

    def grant(previous, role, *, journal=stock):
        roles = {ALICE: "post"}
        if role is not None:
            roles[BOB] = role
        policy = access(previous, roles, stock=journal)
        assert owner("permissions", stock=journal) == policy

    def apply(position, command):
        operation = dict(warehouse=warehouse, request_id=f"DOC-{position}", command=command)
        result = success(call(ALICE, dict(action="apply", operation=operation)))
        step = result["step"]
        assert result == receipt(f"U{ALICE}:DOC-{position}", position, step)
        assert (step["document"], step["op"], step["status"], step["revision"]) == (
            command["document"], command["op"], "OK", command["expected_revision"] + 1)

    first_only, second_only = (dict(role="print", document=name) for name in (first, second))
    assert owner("init", "-", body=opening, stock=stock)["scenario"] == opening
    grant(0, first_only)
    with serve(container, 22, stock=stock):
        refused(call(BOB, one), "NOT_POSTED")
        refused(call(BOB, missing))
        apply(1, issue["command"])
        apply(2, dict(op="post", document=second, expected_revision=0, lines=lines))
        active = owner("backup", f"{PRIVATE}/documents-before.json", stock=stock)
        assert active["entries"] == 2
        base = owner("attest", stock=stock)["scenario_sha256"]
        denied = warehouse_actions(warehouse, first, base, change)
        exact_reply(call(BOB, one), first_form)
        refused(call(BOB, two))
        for request in denied:
            refused(call(BOB, request))
        grant(1, second_only)
        refused(call(BOB, one))
        exact_reply(call(BOB, two), second_form)
        assert owner("backup", f"{PRIVATE}/documents-after.json", stock=stock) == active

        grant(2, "read")
        for uid in (ALICE, BOB):
            exact_reply(call(uid, one), first_form)
            exact_reply(call(uid, two), second_form)
        grant(3, second_only)
        apply(3, dict(op="cancel", document=second, expected_revision=1, lines=[]))
        refused(call(BOB, two), "NOT_POSTED")
        apply(4, dict(op="post", document=second, expected_revision=2, lines=amended))
        exact_reply(call(BOB, two), current)
        # Back up while the scoped permission is still live.
        saved = f"{PRIVATE}/documents.json"
        backup = owner("backup", saved, stock=stock)
        assert backup["entries"] == 4
        grant(4, None)
        refused(call(BOB, two))

    final = owner("report", stock=stock)
    assert owner("restore", saved, backup["sha256"], stock=restored) == final
    refused(invoke(container, OWNER, "permissions", restored), "NO_ACCESS_POLICY")
    refused(invoke(container, OWNER, "serve", restored, LINK, "1"), "NO_ACCESS_POLICY")
    grant(0, None, journal=restored)
    with serve(container, 3, stock=restored):
        refused(call(BOB, two))
        grant(1, second_only, journal=restored)
        exact_reply(call(BOB, two), current)
        refused(call(BOB, one))
    assert owner("backup", f"{PRIVATE}/documents-recovered.json", stock=restored) == backup
    return dict(documents=[first, second], exact_print=True, read_and_post_match=True,
                other_denied=True, denied_actions=[request["action"] for request in denied],
                live_switch=True, not_posted=["absent", "cancelled"], current_revision=current["revision"],
                live_revocation=True, history_unchanged=True, restored_regrant=True)


def history_stamp(container, path):
    # Even replacing the history with identical bytes would change its inode.
    return subprocess.check_output(command(container, OWNER, "stat", "-c", "%d:%i:%z", f"{path}/history.json"),
                                   stdin=subprocess.DEVNULL, timeout=TIMEOUT)


def cancellation(container, owner, call, access, opening, issue, change):
    stock, restored = f"{PRIVATE}/cancel", f"{PRIVATE}/cancel-restored"
    warehouse, document = opening["warehouse"], "RN-001"
    grant = dict(role="cancel", document=document, document_revision=1)
    undo = dict(action="cancel", request_id="UNDO-1", document=document, expected_revision=1)
    expected = dict(schema="rentgen.expense.cancellation/1", document=document, revision=2, posted=False)
    first = issue["command"]
    other = dict(first, document="RN-002", lines=[dict(sku="DUCT", milli=1000)])
    again = dict(first, expected_revision=2, lines=[dict(sku="CABLE", milli=1000)])

    def post(position, command):
        op = dict(warehouse=warehouse, request_id=f"POST-{position}", command=command)
        result = owner("apply", "-", body=op, stock=stock)
        step = result["step"]
        assert result == receipt(op["request_id"], position, step)
        assert (step["document"], step["status"], step["revision"], step["posted"]) == (
            command["document"], "OK", command["expected_revision"] + 1, True)
        return step

    assert owner("init", "-", body=opening, stock=stock)["scenario"] == opening
    access(0, {BOB: grant}, stock=stock, error="INVALID_ACCESS")
    issued, foreign = post(1, first), post(2, other)
    access(0, {BOB: dict(grant, document_revision=3)}, stock=stock, error="INVALID_ACCESS")
    access(0, {ALICE: grant}, stock=stock)
    base = owner("attest", stock=stock)["scenario_sha256"]
    denied = warehouse_actions(warehouse, document, base, change)
    denied.insert(3, dict(action="print", document=document))
    active = owner("backup", f"{PRIVATE}/cancel-active.json", stock=stock)
    with serve(container, 11 + len(denied), stock=stock):
        refused(call(BOB, undo))
        policy = access(1, {BOB: grant, ALICE: grant}, stock=stock)
        assert owner("permissions", stock=stock) == policy
        for code in (other["document"], "RN-404"):
            refused(call(BOB, dict(undo, document=code)))
        for request in denied:
            refused(call(BOB, request))
        assert owner("backup", f"{PRIVATE}/cancel-denied.json", stock=stock) == active

        done = call(BOB, undo)
        exact_reply(done, expected)
        cancelled = history_stamp(container, stock)
        assert call(BOB, undo) == done
        # A different UID cannot retrieve Bob's receipt using the same local ID.
        refused(call(ALICE, undo), "STALE_REVISION")
        refused(call(BOB, dict(undo, request_id="UNDO-2")), "STALE_REVISION")
        assert history_stamp(container, stock) == cancelled
        renewed = post(4, again)
        reposted = history_stamp(container, stock)
        saved = f"{PRIVATE}/cancel.json"
        backup = owner("backup", saved, stock=stock)
        assert backup["entries"] == 4
        refused(call(BOB, dict(undo, request_id="UNDO-3", expected_revision=3)))
        refused(call(BOB, dict(undo, request_id="UNDO-2")), "STALE_REVISION")
        access(2, {ALICE: grant}, stock=stock)
        refused(call(BOB, undo))
        access(3, {BOB: grant}, stock=stock)
        assert call(BOB, undo) == done
    assert history_stamp(container, stock) == reposted

    final = owner("report", stock=stock)
    cancel = dict(op="cancel", document=document, expected_revision=1, lines=[])
    assert final["scenario"] == dict(opening, commands=[first, other, cancel, again])
    moves = [dict(sku="CABLE", delta_milli=12500), dict(sku="SOCKET", delta_milli=4000)]
    balances = [*opening["opening"][:3], dict(sku="DUCT", milli=74000)]
    returned = dict(document=document, op="cancel", revision=2, posted=False, status="OK",
                    movements=moves, balances=balances)
    assert final["trace"]["steps"] == [issued, foreign, returned, renewed]
    assert renewed["balances"] == [dict(sku="CABLE", milli=119000), *balances[1:]]
    register = owner("register", "0", "4", stock=stock)
    assert (register["posted"], register["cancelled"], register["rejected"]) == (3, 1, 0)
    assert [m for m in register["movements"] if m["reverses_step"] is not None] == [
        dict(step=3, document=document, revision=2, op="cancel", **move, reverses_step=1) for move in moves]
    assert owner("backup", f"{PRIVATE}/cancel-retried.json", stock=stock) == backup
    assert owner("restore", saved, backup["sha256"], stock=restored) == final
    refused(invoke(container, OWNER, "permissions", restored), "NO_ACCESS_POLICY")
    refused(invoke(container, OWNER, "serve", restored, LINK, "1"), "NO_ACCESS_POLICY")
    access(0, {BOB: grant}, stock=restored)
    recovered = history_stamp(container, restored)
    with serve(container, 1, stock=restored):
        assert call(BOB, undo) == done
    assert history_stamp(container, restored) == recovered
    assert owner("backup", f"{PRIVATE}/cancel-recovered.json", stock=restored) == backup
    return dict(document=document, granted_revision=grant["document_revision"], cancelled_revision=returned["revision"],
                reposted_revision=renewed["revision"], entries=backup["entries"], returns=register["cancelled"],
                pregrant_denied=True, future_grant_refused=True, other_denied=True,
                denied_actions=[request["action"] for request in denied], exact_receipt=True, retry_identical=True,
                stale_refused=True, revoked_retry_denied=True, repost_protected=True, regrant_retry_identical=True,
                policy_absent=True, restored_retry_identical=True, backup_unchanged=True)


def quantity_history(owner, stock, opening, issue, request, backup, *, uid=BOB):
    def compact(value):
        return json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode()

    warehouse, document = opening["warehouse"], request["document"]
    amount = request["new_milli"]
    total = 7500 + amount
    lines = [dict(sku="SOCKET", milli=4000), dict(sku="CABLE", milli=7500), dict(sku="CABLE", milli=amount)]
    cancel = dict(op="cancel", document=document, expected_revision=1, lines=[])
    post = dict(op="post", document=document, expected_revision=2, lines=lines)
    # Reconstruct the complete pinned backup independently, including the
    # original issue and both new scoped keys. No raw journal leaves the container.
    key = f"Q{uid}:{request['request_id']}"
    history = dict(schema="rentgen.expense.history/3", initial=opening, entries=[
        issue, dict(issue, request_id=f"{key}-C", command=cancel), dict(issue, request_id=f"{key}-P", command=post)])
    raw = compact(dict(schema="rentgen.expense.backup/1", history=history,
                       sha256=hashlib.sha256(compact(history)).hexdigest())) + b"\n"
    assert backup == dict(sha256=hashlib.sha256(raw).hexdigest(), bytes=len(raw), warehouse=warehouse, entries=3)
    final = owner("report", stock=stock)
    scenario = dict(opening, commands=[issue["command"], cancel, post])
    assert final["scenario"] == scenario
    issued, returned, changed = final["trace"]["steps"]
    assert (issued["revision"], issued["posted"], issued["status"]) == (1, True, "OK")
    assert returned == dict(document=document, op="cancel", revision=2, posted=False, status="OK",
                            movements=[dict(sku="CABLE", delta_milli=12500), dict(sku="SOCKET", delta_milli=4000)],
                            balances=opening["opening"])
    closing = dict(CABLE=120000 - total, SOCKET=36000, SWITCH=24000, DUCT=75000)
    assert changed == dict(document=document, op="post", revision=3, posted=True, status="OK",
                           movements=[dict(sku="CABLE", delta_milli=-total), dict(sku="SOCKET", delta_milli=-4000)],
                           balances=[dict(sku=sku, milli=milli) for sku, milli in closing.items()])
    assert owner("print-form", "3", stock=stock) == dict(
        schema="rentgen.expense.print-form/1", warehouse=warehouse, document=document, revision=3,
        issued_at=3, verified_through=3, scenario_sha256=hashlib.sha256(compact(scenario)).hexdigest(),
        lines=lines, totals=[dict(sku="CABLE", milli=total), dict(sku="SOCKET", milli=4000)])
    return final, closing


def quantity(container, owner, call, access, opening, issue, change):
    stock, restored = f"{PRIVATE}/quantity", f"{PRIVATE}/quantity-restored"
    document = "RN-001"
    grant = dict(role="quantity", document=document, document_revision=1, line=3, new_milli=107500)
    request = dict(action="quantity", request_id="LINE-3", document=document, expected_revision=1,
                   line=3, new_milli=107500)
    excess = dict(request, new_milli=113500)
    expected = dict(schema="rentgen.expense.quantity/1", document=document, revision=3, posted=True,
                    line=3, new_milli=107500)
    assert issue["command"]["lines"][2] == dict(sku="CABLE", milli=5000)
    assert owner("init", "-", body=opening, stock=stock)["scenario"] == opening
    issued = owner("apply", "-", body=issue, stock=stock)
    assert issued == receipt(issue["request_id"], 1, issued["step"])
    before = owner("backup", f"{PRIVATE}/quantity-before.json", stock=stock)
    assert before["entries"] == 1
    original = history_stamp(container, stock)
    base = owner("attest", stock=stock)["scenario_sha256"]
    denied = warehouse_actions(opening["warehouse"], document, base, change) + [
        dict(action="print", document=document),
        dict(action="cancel", request_id="UNDO", document=document, expected_revision=1)]
    # Line 2 has the same SKU. A smaller quantity is also outside the exact grant.
    outside = [dict(request, line=2), dict(request, new_milli=107499), excess,
               dict(request, document="RN-404"), dict(request, expected_revision=3)]
    access(0, {ALICE: "read", BOB: "post"}, stock=stock)
    with serve(container, 7 + len(denied) + len(outside), stock=stock):
        for uid in (ALICE, BOB):
            refused(call(uid, request))
        access(1, {ALICE: dict(role="print", document=document),
                   BOB: dict(role="cancel", document=document, document_revision=1)}, stock=stock)
        for uid in (ALICE, BOB):
            refused(call(uid, request))
        access(2, {BOB: dict(grant, new_milli=excess["new_milli"])}, stock=stock)
        refused(call(BOB, request))
        # 7500 + 113500 exceeds the original 120000. Neither half of the
        # correction may survive, and the request ID must remain available.
        refused(call(BOB, excess), "INSUFFICIENT_STOCK")
        policy = access(3, {BOB: grant}, stock=stock)
        assert owner("permissions", stock=stock) == policy
        for attempt in outside + denied:
            refused(call(BOB, attempt))
        assert history_stamp(container, stock) == original
        assert owner("backup", f"{PRIVATE}/quantity-denied.json", stock=stock) == before
        done = call(BOB, request)
        exact_reply(done, expected)

    saved = f"{PRIVATE}/quantity.json"
    committed = history_stamp(container, stock)
    backup = owner("backup", saved, stock=stock)
    final, closing = quantity_history(owner, stock, opening, issue, request, backup)
    with serve(container, 5, stock=stock):
        assert call(BOB, request) == done
        refused(call(BOB, dict(request, line=2)))
        refused(call(BOB, dict(request, request_id="ANOTHER")), "STALE_REVISION")
        access(4, {ALICE: "read"}, stock=stock)
        refused(call(BOB, request))
        access(5, {BOB: grant}, stock=stock)
        assert call(BOB, request) == done
    assert history_stamp(container, stock) == committed
    assert owner("backup", f"{PRIVATE}/quantity-retried.json", stock=stock) == backup
    assert owner("restore", saved, backup["sha256"], stock=restored) == final
    refused(invoke(container, OWNER, "permissions", restored), "NO_ACCESS_POLICY")
    refused(invoke(container, OWNER, "serve", restored, LINK, "1"), "NO_ACCESS_POLICY")
    access(0, {BOB: grant}, stock=restored)
    recovered = history_stamp(container, restored)
    with serve(container, 1, stock=restored):
        assert call(BOB, request) == done
    assert history_stamp(container, restored) == recovered
    assert owner("backup", f"{PRIVATE}/quantity-recovered.json", stock=restored) == backup
    return dict(document=document, granted_revision=grant["document_revision"], line=grant["line"],
                previous_milli=5000, rejected_milli=excess["new_milli"], new_milli=grant["new_milli"],
                revision=expected["revision"], entries=backup["entries"], closing_milli=closing,
                scope_enforced=True, other_actions_denied=True, other_roles_denied=True, rejected_unchanged=True,
                duplicate_sku_preserved=True, exact_receipt=True, history_v3_pair=True, stale_refused=True,
                restart_retry_identical=True, revoked_retry_denied=True, policy_absent=True,
                restored_retry_identical=True, backup_unchanged=True)


def quantity_contenders(container, stock):
    # A single listener dispatches sequentially. Two independent listeners
    # must serialize changes through the lock on the same journal directory.
    second = "/box/race"
    subprocess.run(command(container, OWNER, "mkdir", "-m", "0710", second),
                   stdin=subprocess.DEVNULL, check=True, timeout=TIMEOUT)
    with ExitStack() as stack:
        for link in (LINK, second):
            stack.enter_context(serve(container, 1, stock=stock, link=link))
        clients = {uid: stack.enter_context(child(container, uid, "/peer-cut", "quantity"))
                   for uid in (ALICE, BOB)}
        # Both listeners have sent READY. Each peer confirms its whole
        # request is in the socket before either peer may send EOF.
        deadline = time.monotonic() + 3
        for proc in clients.values():
            wait_marker(proc, b"CONNECTED\n", deadline=deadline)
        for proc in clients.values():
            proc.stdin.write(b"+")
            proc.stdin.flush()
        replies = {}
        deadline = time.monotonic() + TIMEOUT
        for uid, proc in clients.items():
            out, err = proc.communicate(timeout=deadline - time.monotonic())
            assert proc.returncode == 0 and not err, (proc.returncode, err[:80])
            replies[uid] = out
    return replies


def race_inputs():
    document = "RN-001"
    choices = {ALICE: 102500, BOB: 107500}
    grants = {uid: dict(role="quantity", document=document, document_revision=1, line=3, new_milli=amount)
              for uid, amount in choices.items()}
    requests = {uid: dict(action="quantity", request_id="RACE", document=document,
                          expected_revision=1, line=3, new_milli=amount) for uid, amount in choices.items()}
    return document, choices, grants, requests


def quantity_race(container, owner, call, access, opening, issue):
    stock, restored = f"{PRIVATE}/quantity-race", f"{PRIVATE}/quantity-race-restored"
    document, choices, grants, requests = race_inputs()
    assert owner("init", "-", body=opening, stock=stock)["scenario"] == opening
    issued = owner("apply", "-", body=issue, stock=stock)
    assert issued == receipt(issue["request_id"], 1, issued["step"])
    policy = access(0, grants, stock=stock)
    assert owner("permissions", stock=stock) == policy
    replies = quantity_contenders(container, stock)
    stale = [uid for uid, wire in replies.items() if wire == b'{"error":"STALE_REVISION"}\n']
    assert len(stale) == 1, "expected a single stale quantity request"
    rejected = stale[0]
    winner, = (uid for uid in replies if uid != rejected)
    expected = dict(schema="rentgen.expense.quantity/1", document=document, revision=3, posted=True,
                    line=3, new_milli=choices[winner])
    assert replies[winner] == b'{"ok":' + reply_bytes(expected) + b'}\n'

    # Check the canonical /3 backup against the winner alone. A mixed pair,
    # an extra refusal or a receipt stored under the other UID changes its hash.
    saved = f"{PRIVATE}/quantity-race.json"
    backup = owner("backup", saved, stock=stock)
    final, closing = quantity_history(owner, stock, opening, issue, requests[winner], backup, uid=winner)
    assert closing["CABLE"] == {ALICE: 10000, BOB: 5000}[winner]

    def retry(path):
        frozen = history_stamp(container, path)
        with serve(container, 2, stock=path):
            refused(call(rejected, requests[rejected]), "STALE_REVISION")
            exact_reply(call(winner, requests[winner]), expected)
        assert history_stamp(container, path) == frozen
        assert owner("backup", f"{path}-retried.json", stock=path) == backup

    retry(stock)
    assert owner("restore", saved, backup["sha256"], stock=restored) == final
    refused(invoke(container, OWNER, "permissions", restored), "NO_ACCESS_POLICY")
    refused(invoke(container, OWNER, "serve", restored, LINK, "1"), "NO_ACCESS_POLICY")
    assert access(0, grants, stock=restored) == owner("permissions", stock=restored) == policy
    retry(restored)
    handoff = (transfer_bytes(container, saved, backup), backup, final, grants, requests, winner, expected)
    return handoff, dict(clients=len(requests), connected_before_eof=len(replies), line=expected["line"],
                choices_milli=sorted(choices.values()), shared_request_id=True, entries=backup["entries"],
                revision=expected["revision"], accepted=len(replies) - len(stale), refused=len(stale),
                error="STALE_REVISION", history_v3_pair=True, restart_retries_identical=True,
                policy_absent=True, restored_retries_identical=True, backup_unchanged=True)


def transfer_bytes(container, path, receipt):
    # A bounded, pinned synthetic backup is the only data file copied between
    # containers. Do not mount a state directory or export access.json.
    size = receipt["bytes"]
    assert type(size) is int and 0 < size <= 8192
    raw = subprocess.check_output(command(container, OWNER, "head", "-c", str(size + 1), path),
                                  stdin=subprocess.DEVNULL, timeout=TIMEOUT)
    assert len(raw) == size and hashlib.sha256(raw).hexdigest() == receipt["sha256"]
    return raw


def bind_transfer_users(container, owner, backup, mapping, winner, wrong):
    """Bind new UIDs on an empty policy. A mapping alone grants no rights."""
    users = sorted((dict(uid=now, history_uid=then) for then, now in mapping.items()),
                   key=lambda row: row["uid"])
    body = dict(warehouse=backup["warehouse"], backup_sha256=backup["sha256"], users=users)
    roster = dict(schema="rentgen.expense.history-users/1", warehouse=body["warehouse"],
                  backup_sha256=body["backup_sha256"], history_schema="rentgen.expense.history/3",
                  entries=backup["entries"], owner_entries=backup["entries"] - 2,
                  users=[dict(history_uid=winner, entries=2)])
    assert owner("history-users") == roster

    def rejected(request, error):
        refused(invoke(container, OWNER, "bind-users", STOCK, "-", body=request), error)
    rejected(dict(body, backup_sha256=wrong), "BACKUP_MISMATCH")
    rejected(dict(body, users=[u for u in users if u["history_uid"] != winner]), "INVALID_IDENTITIES")
    rejected(dict(body, users=[users[0], dict(users[1], history_uid=users[0]["history_uid"])]),
             "INVALID_IDENTITIES")
    refused(invoke(container, OWNER, "permissions", STOCK), "NO_ACCESS_POLICY")
    identities = dict(backup_sha256=body["backup_sha256"], history_schema="rentgen.expense.history/3",
                      entries=backup["entries"], users=users)
    policy = dict(schema="rentgen.expense.access/2", warehouse=body["warehouse"], revision=1,
                  members=[], identities=identities)
    assert owner("bind-users", "-", body=dict(body, users=users[::-1])) == policy
    assert owner("bind-users", "-", body=body) == owner("permissions") == policy
    switched = [dict(user, history_uid=other["history_uid"]) for user, other in zip(users, users[::-1])]
    rejected(dict(body, users=switched), "STALE_ACCESS")
    refused(invoke(container, OWNER, "access", STOCK, "1", "-",
                   body=dict(warehouse=body["warehouse"], members=[dict(uid=winner, role="post")])),
            "INVALID_ACCESS")
    assert owner("permissions") == policy
    assert owner("history-users") == roster
    return policy


# The only backups allowed into the hosted transfer experiment. The two
# synthetic RACE outcomes and their single reversals are independently
# reconstructed from opening.json and issue.json by test_expense_restore.
MOVE_UIDS = ((23102, 23103), (24103, 24102))
MOVE_SHA256 = {
    ALICE: ("85ccd1789c8dffb2ca40e199baac1c1e6987c13e26007b2e69881450aa364ff0",
            "252eb8f5a7deca68bf2bbac76f6de0069ad47a5335f7bd89dc7eaead8812ea04"),
    BOB: ("5eed71e9ae42e7cdbb26a3993481f6ae28240928905fd98a4f831d748cb256cd",
          "bddd83b59724b4618d08474f83f32bb1e2e915b05f36d6e609db4e2a016fa978"),
}


def checked_move(raw, winner, *, final):
    expected = MOVE_SHA256.get(winner)
    if expected is None or type(final) is not bool or len(raw) != (1081 if final else 951):
        raise ValueError("Unexpected teaching backup")
    if hashlib.sha256(raw).hexdigest() != expected[int(final)]:
        raise ValueError("Unexpected teaching backup")
    return raw


def transfer_node(container, handoff, move, *, remap):
    """One clean installation. The second must replay the first return."""
    assert move in (0, 1)
    raw, backup, report, grants, requests, winner, expected = handoff
    loser, = [uid for uid in requests if uid != winner]
    former = set(requests)
    if remap and move:
        former.update(MOVE_UIDS[0])
    warehouse = backup["warehouse"]
    cancel = dict(warehouse=warehouse, request_id="AFTER-RACE",
                  command=dict(op="cancel", document=expected["document"], expected_revision=3, lines=[]))
    incoming, exported = f"{PRIVATE}/incoming.json", f"{PRIVATE}/exported.json"
    def guest(*args, data=b""):
        return subprocess.check_output(command(container, OWNER, *args), input=data, timeout=TIMEOUT)
    def owner(action, *args, body=b""):
        return success(invoke(container, OWNER, action, STOCK, *args, body=body))
    def peer(uid, request):
        return invoke(container, uid, "call", LINK, str(OWNER), "-", body=request)
    def call(uid, request):
        return peer(mapping[uid], request)
    def grant(revision, policy):
        members = sorted((dict(uid=mapping[uid], **role) for uid, role in policy.items()),
                         key=lambda row: row["uid"])
        base = initial["revision"] + revision
        installed = owner("access", str(base), "-", body=dict(warehouse=warehouse, members=members))
        assert installed == owner("permissions") == dict(initial, revision=base + 1, members=members)

    assert guest("chmod", "0700", PRIVATE) == b""
    assert guest("ls", "-A", PRIVATE) == b""
    assert guest("sh", "-ecu", 'umask 077; set -C; cat > "$1"', "receive", incoming, data=raw) == b""
    assert guest("stat", "-c", "%u:%g:%a:%h", incoming) == f"{OWNER}:{GROUP}:600:1\n".encode()
    pin = backup["sha256"]
    wrong = ("1" if pin[0] == "0" else "0") + pin[1:]
    refused(invoke(container, OWNER, "restore", STOCK, incoming, wrong), "BACKUP_MISMATCH")
    assert guest("ls", "-A", PRIVATE) == b"incoming.json\n"
    assert owner("restore", incoming, pin) == owner("report") == report
    check_directories(container, OWNER, "700")
    refused(invoke(container, OWNER, "permissions", STOCK), "NO_ACCESS_POLICY")
    refused(invoke(container, OWNER, "serve", STOCK, LINK, "1"), "NO_ACCESS_POLICY")
    frozen = history_stamp(container, STOCK)
    refused(invoke(container, OWNER, "restore", STOCK, incoming, pin), "ALREADY_EXISTS")
    initial = dict(schema="rentgen.expense.access/1", warehouse=warehouse, revision=0, members=[])
    mapping = {uid: uid for uid in requests}
    if remap:
        # Both hosts use new accounts. The second reverses numeric order.
        mapping = dict(zip((ALICE, BOB), MOVE_UIDS[move]))
        assert set(mapping) == set(requests)
        assert set(mapping.values()).isdisjoint(set(mapping) | former)
        initial = bind_transfer_users(container, owner, backup, mapping, winner, wrong)
        with serve(container, 2):
            for uid, request in requests.items():
                refused(call(uid, request))
    grant(0, grants)
    if remap:
        with serve(container, len(former) + 3):
            for uid in sorted(former):
                refused(peer(uid, requests[winner]))
            refused(call(winner, dict(requests[winner], history_uid=winner)), "INVALID_REQUEST")
            for reserved in ("history-users", "bind-users"):
                refused(call(winner, dict(action=reserved)), "INVALID_REQUEST")
    altered = dict(requests[winner], new_milli=requests[winner]["new_milli"] - 1)
    with serve(container, 4):
        exact_reply(call(winner, requests[winner]), expected)
        refused(call(loser, requests[loser]), "STALE_REVISION")
        # Even after reauthorizing the different amount, the same ID
        # cannot stand for two distinct operations by the same UID.
        grant(1, {**grants, winner: dict(grants[winner], new_milli=altered["new_milli"])})
        refused(call(winner, requests[winner]))
        refused(call(winner, altered), "REQUEST_CONFLICT")
    grant(2, grants)
    if remap:
        with serve(container, 2):
            grant(3, {})
            refused(call(winner, requests[winner]))
            grant(4, grants)
            exact_reply(call(winner, requests[winner]), expected)
        assert owner("permissions")["identities"] == initial["identities"]
    assert history_stamp(container, STOCK) == frozen
    assert owner("backup", f"{PRIVATE}/unchanged.json") == backup
    assert transfer_bytes(container, incoming, backup) == raw

    # The second node writes once. Its successor must replay exactly
    # that cancellation, with no duplicate return or replacement.
    result = owner("apply", "-", body=cancel)
    current = owner("report")
    saved = history_stamp(container, STOCK)
    assert result == receipt(cancel["request_id"], 4, current["trace"]["steps"][-1])
    if move == 0:
        assert current["scenario"] == dict(report["scenario"], commands=[
            *report["scenario"]["commands"], cancel["command"]])
        assert current["trace"]["steps"][:-1] == report["trace"]["steps"]
        assert result["step"] == dict(document=expected["document"], op="cancel", revision=4,
            posted=False, status="OK", balances=report["scenario"]["opening"],
            movements=[dict(sku="CABLE", delta_milli=7500 + expected["new_milli"]),
                       dict(sku="SOCKET", delta_milli=4000)])
    else:
        assert frozen == saved and current == report
    with serve(container, 2):
        refused(call(loser, requests[loser]), "STALE_REVISION")
        exact_reply(call(winner, requests[winner]), expected)
    assert owner("apply", "-", body=cancel) == result
    assert history_stamp(container, STOCK) == saved
    assert owner("report") == current
    output = owner("backup", exported)
    assert output["entries"] == 4 and output["warehouse"] == warehouse
    next_bytes = transfer_bytes(container, exported, output)
    if move == 0:
        assert output["sha256"] != backup["sha256"]
    else:
        assert next_bytes == raw and output == backup
    next_handoff = (next_bytes, output, current, grants, requests, winner, expected)
    return next_handoff, result, [mapping[ALICE], mapping[BOB]]


def transfer_race(origin, handoff, *, remap=False):
    """Recover the disputed line, cancel on the new node, recover that result again."""
    original_entries = handoff[1]["entries"]
    source_sha = handoff[1]["sha256"]
    previous = {origin}
    targets = []
    for move in range(2):
        with sandbox() as container:
            assert container not in previous
            previous.add(container)
            handoff, result, users = transfer_node(container, handoff, move, remap=remap)
            targets.append(users)
    backup = handoff[1]
    result_row = dict(containers=len(previous), moves=2, original_entries=original_entries,
                final_entries=backup["entries"], final_revision=result["step"]["revision"],
                original_sha256=source_sha, final_sha256=backup["sha256"],
                closing_milli={r["sku"]: r["milli"] for r in result["step"]["balances"]},
                preserved_uids=not remap, policy_absent=True, wrong_pin_refused=True, overwrite_refused=True,
                original_reply_exact=True, stale_refused=True, changed_retry_refused=True,
                denied_before_regrant=True, single_return=True, final_backup_identical=True)
    if remap:
        result_row.update(targets=targets, roster_exact=True, owner_commands_private=True,
                          wrong_binding_pin_refused=True, missing_or_duplicate_refused=True,
                          binding_retry_exact=True, rebind_refused=True, unmapped_role_refused=True,
                          no_implicit_grants=True, former_uids_denied=True, peer_identity_refused=True,
                          revoked_retry_denied=True, regrant_exact=True)
    return result_row


def quantity_disconnect(container, owner, call, access, opening, issue):
    stock = f"{PRIVATE}/quantity-disconnect"
    saved, restored = f"{stock}.json", f"{stock}-restored"
    request = dict(action="quantity", request_id="CUT-3", document="RN-001", expected_revision=1,
                   line=3, new_milli=107500)
    other = dict(request, new_milli=102500)
    grant = dict(role="quantity", document="RN-001", document_revision=1, line=3, new_milli=107500)
    grants = {ALICE: grant, BOB: dict(grant, new_milli=other["new_milli"])}
    assert owner("init", "-", body=opening, stock=stock)["scenario"] == opening
    issued = owner("apply", "-", body=issue, stock=stock)
    assert issued == receipt(issue["request_id"], 1, issued["step"])
    policy = access(0, grants, stock=stock)
    assert owner("permissions", stock=stock) == policy

    # CUT signals EOF with the reply disabled. Bob's response on this same
    # sequential listener proves Alice's request finished before any retry.
    with serve(container, 2, stock=stock), cut(container, "quantity-cut"):
        refused(call(BOB, other), "STALE_REVISION")
    committed = history_stamp(container, stock)
    backup = owner("backup", saved, stock=stock)
    final, closing = quantity_history(owner, stock, opening, issue, request, backup, uid=ALICE)
    assert closing["CABLE"] == 5000

    expected = dict(schema="rentgen.expense.quantity/1", document="RN-001", revision=3,
                    posted=True, line=3, new_milli=107500)
    with serve(container, 2, stock=stock):
        retry = call(ALICE, request)
        exact_reply(retry, expected)
        revoked = access(1, {BOB: grants[BOB]}, stock=stock)
        refused(call(ALICE, request))
    assert history_stamp(container, stock) == committed
    assert owner("backup", f"{stock}-retried.json", stock=stock) == backup

    assert owner("restore", saved, backup["sha256"], stock=restored) == final
    refused(invoke(container, OWNER, "permissions", restored), "NO_ACCESS_POLICY")
    refused(invoke(container, OWNER, "serve", restored, LINK, "1"), "NO_ACCESS_POLICY")
    recovered = history_stamp(container, restored)
    assert access(0, grants, stock=restored) == owner("permissions", stock=restored) == policy
    with serve(container, 2, stock=restored):
        refused(call(BOB, other), "STALE_REVISION")
        assert call(ALICE, request) == retry
    assert history_stamp(container, restored) == recovered
    assert owner("backup", f"{restored}.json", stock=restored) == backup
    assert history_stamp(container, stock) == committed
    assert owner("permissions", stock=stock) == revoked
    return dict(clients=len(grants), line=request["line"], cut_milli=request["new_milli"],
                other_milli=other["new_milli"], shared_request_id=True, other_error="STALE_REVISION",
                entries_before_retry=backup["entries"], revision=expected["revision"], closing_milli=closing,
                history_v3_pair=True, listener_survived=True, restart_retry_exact=True, revoked_retry_denied=True,
                policy_absent=True, restored_retry_identical=True, restored_stale_refused=True,
                history_unchanged=True, backup_unchanged=True)


def exercise(container, peer_digest):
    opening = json.loads((FIXTURES / "opening.json").read_bytes())
    issue = json.loads((FIXTURES / "issue.json").read_bytes())
    change = json.loads((FIXTURES / "correction.json").read_bytes())
    warehouse = opening["warehouse"]
    report, attest = {"action": "report"}, {"action": "attest"}
    order = dict(action="apply", operation=dict(issue, request_id="ORDER"))
    query = turnover("Товар, НачальныйОстаток, Расход, Возврат, КонечныйОстаток")
    invalid_query = turnover("*")
    expected_rows = dict(
        schema="rentgen.expense.rows/1", warehouse=warehouse, table="Обороты", after=0, through=1,
        columns=[dict(name="Товар", kind="sku"), dict(name="НачальныйОстаток", kind="milli"),
                 dict(name="Расход", kind="milli"), dict(name="Возврат", kind="milli"),
                 dict(name="КонечныйОстаток", kind="milli")],
        rows=[["CABLE", 120000, 12500, 0, 107500]],
    )
    revisions = []

    def owner(action, *args, body=b"", stock=STOCK):
        return success(invoke(container, OWNER, action, stock, *args, body=body))

    def call(uid, request):
        return invoke(container, uid, "call", LINK, str(OWNER), "-", body=request)

    def access(previous, roles, *, uid=OWNER, error=None, stock=STOCK):
        members = [dict(uid=key, **role) if isinstance(role, dict) else dict(uid=key, role=role)
                   for key, role in roles.items()]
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
    for uid in (ALICE, BOB):
        check_directories(container, uid, "710")
        refused(invoke(container, uid, "report", STOCK), "UNSAFE_JOURNAL")
        access(1, {uid: "post"}, uid=uid, error="UNSAFE_JOURNAL")
    subprocess.run(command(container, OWNER, "chmod", "0700", PRIVATE),
                   stdin=subprocess.DEVNULL, check=True, timeout=TIMEOUT)
    check_directories(container, OWNER, "700")

    # Verify read access and both write restrictions against the same base.
    with serve(container, 14):
        assert success(call(BOB, report)) == initial
        refused(call(BOB, order))
        refused(call(ALICE, dict(order, uid=BOB)), "INVALID_REQUEST")
        original = call(ALICE, order)
        before = owner("report")
        assert before["scenario"] == dict(opening, commands=[issue["command"]])
        first, = before["trace"]["steps"]
        assert success(original) == receipt("U22102:ORDER", 1, first)
        assert first["balances"][0] == dict(sku="CABLE", milli=107500)
        # Both roles see the same interval. A hidden filter must expose
        # neither its name nor its bound value in the projected response.
        snapshot = owner("backup", f"{PRIVATE}/before-query.json")
        for uid in (BOB, ALICE):
            exact_reply(call(uid, query), expected_rows)
        exact_reply(call(BOB, turnover("Расход")), dict(
            expected_rows, columns=[dict(name="Расход", kind="milli")], rows=[[12500]]))
        refused(call(BOB, invalid_query), "INVALID_QUERY_SYNTAX")
        assert owner("backup", f"{PRIVATE}/after-query.json") == snapshot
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

    base_file = f"{PRIVATE}/corrected.json"
    base_backup = owner("backup", base_file)
    assert base_backup["entries"] == 3 and base_backup["warehouse"] == warehouse

    # Release both connected clients together. Either UID may win the last five metres.
    requests = {}
    for uid, document in ((ALICE, "RN-002"), (BOB, "RN-003")):
        post = dict(op="post", document=document, expected_revision=0, lines=[dict(sku="CABLE", milli=5000)])
        requests[uid] = dict(action="apply", operation=dict(warehouse=warehouse, request_id="LAST", command=post))
    with serve(container, 18):
        assert success(call(BOB, report)) == corrected
        access(1, {BOB: "post", ALICE: "post"})
        final, replies = contend(container, owner, STOCK, corrected, requests)
        for uid in replies:
            assert call(uid, requests[uid]) == replies[uid]
        assert call(ALICE, order) == original and call(ALICE, fix) == fixed

        # Revoke on this live listener. Even malformed input and old receipts
        # must hit the new access policy before parsing or replay.
        access(2, {BOB: "post"})
        for request in (b"{", report, order, fix, query, invalid_query):
            refused(call(ALICE, request))
        assert success(call(BOB, report)) == final
        original_policy = access(3, {BOB: "post", ALICE: "read"})
        assert success(call(ALICE, report)) == final
        exact_reply(call(ALICE, query), expected_rows)
        refused(call(ALICE, order))
        refused(call(ALICE, fix))

    with serve(container, 8):
        assert success(call(ALICE, report)) == final
        refused(call(ALICE, requests[ALICE]))
        assert call(BOB, requests[BOB]) == replies[BOB]
        assert success(call(BOB, attest)) == owner("attest")
        for uid in (ALICE, BOB):
            for action in ("backup-delta", "restore-delta"):
                refused(call(uid, dict(action=action)), "INVALID_REQUEST")
    assert owner("report") == final
    register = owner("register", "0", "5")
    assert (register["posted"], register["cancelled"], register["rejected"]) == (3, 1, 1)
    assert register["balances"][0] == dict(sku="CABLE", opening_milli=120000, issued_milli=132500,
                                           returned_milli=12500, closing_milli=0)

    # Restore the journal to a fresh directory. The owner must explicitly
    # authorize local users again before serving even the original receipts.
    saved, restored = f"{PRIVATE}/warehouse.json", f"{PRIVATE}/restored"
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
    assert owner("backup", f"{PRIVATE}/replayed.json", stock=restored) == backup
    assert owner("permissions") == original_policy

    # Repeat just the first order on an independent journal. The first run
    # above gave us the exact receipt and backup of this one-entry history.
    isolated = f"{PRIVATE}/disconnect"
    assert owner("init", "-", body=opening, stock=isolated) == initial
    access(0, {BOB: "read", ALICE: "post"}, stock=isolated)
    empty_file = f"{PRIVATE}/empty.json"
    empty = owner("backup", empty_file, stock=isolated)
    assert empty["entries"] == 0
    with serve(container, 4, stock=isolated):
        # CUT means that the client has disabled replies and sent EOF.
        # This listener processes connections in order, so Bob's report
        # proves the previous request finished before we inspect the bytes.
        with cut(container, "truncated"):
            assert success(call(BOB, report)) == initial
        assert owner("backup", f"{PRIVATE}/truncated.json", stock=isolated) == empty
        with cut(container, "complete"):
            assert success(call(BOB, report)) == before
    committed = owner("backup", f"{PRIVATE}/committed.json", stock=isolated)
    assert committed == snapshot and committed["entries"] == 1

    with serve(container, 5, stock=isolated):
        assert call(ALICE, order) == original
        access(1, {BOB: "read"}, stock=isolated)
        refused(call(ALICE, report))
        refused(call(ALICE, order))
        cancel = json.loads((FIXTURES / "cancel.json").read_bytes())
        refused(call(ALICE, dict(action="apply", operation=cancel)))
        assert success(call(BOB, report)) == before
    assert owner("backup", f"{PRIVATE}/retried.json", stock=isolated) == committed

    # The isolated opening is also the full v1 base of the shared v2 history.
    # /box is traversable and writable by both peers. Only the delta is private.
    delta_file, replica = "/box/warehouse.delta", "/box/replica"
    delta = owner("backup-delta", empty_file, empty["sha256"], delta_file)
    assert (delta["schema"], delta["warehouse"]) == ("rentgen.expense.delta-receipt/1", warehouse)
    assert (delta["base_entries"], delta["added_entries"], delta["entries"]) == (0, 5, 5)
    assert (delta["base_sha256"], delta["final_sha256"]) == (empty["sha256"], backup["sha256"])
    for uid in (ALICE, BOB):
        # Give the peer a valid, independently created base so that failure
        # cannot be explained by the first file check of either command.
        seed, local = f"/box/seed-{uid}", f"/box/base-{uid}.json"
        assert success(invoke(container, uid, "init", seed, "-", body=opening)) == initial
        assert success(invoke(container, uid, "backup", seed, local)) == empty
        modes = subprocess.check_output(command(container, uid, "stat", "-c", "%u:%g:%a:%h:%s", local, delta_file),
                                        stdin=subprocess.DEVNULL, timeout=TIMEOUT, text=True)
        assert modes.splitlines() == [f"{uid}:{GROUP}:600:1:{empty['bytes']}",
                                      f"{OWNER}:{GROUP}:600:1:{delta['bytes']}"]
        refused(invoke(container, uid, "backup-delta", STOCK, local, empty["sha256"], replica), "UNSAFE_JOURNAL")
        refused(invoke(container, uid, "restore-delta", replica, local, empty["sha256"], delta_file, delta["sha256"]),
                "UNSAFE_BACKUP")
    # A refused command must not have occupied this exact destination.
    assert owner("restore-delta", empty_file, empty["sha256"], delta_file, delta["sha256"], stock=replica) == final
    refused(invoke(container, OWNER, "permissions", replica), "NO_ACCESS_POLICY")
    refused(invoke(container, OWNER, "serve", replica, LINK, "1"), "NO_ACCESS_POLICY")
    for uid in (ALICE, BOB):
        access(0, {uid: "post"}, uid=uid, stock=replica, error="UNSAFE_JOURNAL")
    # Reverse the original roles. Replaying an existing request still needs
    # post permission on this particular journal.
    policy = access(0, {ALICE: "post", BOB: "read"}, stock=replica)
    with serve(container, 6, stock=replica):
        assert success(call(BOB, report)) == final
        refused(call(BOB, requests[BOB]))
        assert call(ALICE, order) == original
        assert call(ALICE, fix) == fixed
        assert call(ALICE, requests[ALICE]) == replies[ALICE]
        access(1, {BOB: "post"}, stock=replica)
        assert call(BOB, requests[BOB]) == replies[BOB]
    assert owner("backup", f"{PRIVATE}/replica.json", stock=replica) == backup
    documents = document_access(container, owner, call, access, opening, issue, change)
    cancelled = cancellation(container, owner, call, access, opening, issue, change)
    changed = quantity(container, owner, call, access, opening, issue, change)
    handoff, raced = quantity_race(container, owner, call, access, opening, issue)
    disconnected = quantity_disconnect(container, owner, call, access, opening, issue)
    resumed = resume_contention(container, owner, call, access, requests, corrected,
                                (base_file, base_backup), (saved, backup))
    assert owner("backup", f"{PRIVATE}/source.json") == backup
    assert owner("permissions") == original_policy
    return handoff, dict(
        access_revisions=revisions, stale_access_refused=True, direct_access_refused=True,
        forged_uid_refused=True, read_only_enforced=True, live_revocation=True, read_regrant=True,
        query=dict(read_and_post_match=True, projection_only=True, syntax_refused=True,
                   history_unchanged=True, revoked_before_parse=True, read_regrant=True),
        document_access=documents, cancellation=cancelled, quantity=changed, quantity_race=raced,
        quantity_disconnect=disconnected,
        correction=dict(rejected_milli=121000, posted_milli=115000, revision=steps[2]["revision"]),
        contention_connected_before_eof=len(replies),
        contention=[dict(request_id=result["request_id"], position=result["position"],
                         status=result["step"]["status"]) for result in map(success, replies.values())],
        closing_cable_milli=final["trace"]["steps"][-1]["balances"][0]["milli"], retries_identical=True,
        reopened=True, owner_steps=len(final["trace"]["steps"]),
        resumed=resumed,
        disconnect=dict(peer_cut_sha256=peer_digest, truncated_unchanged=True, listener_survived=True,
                        committed_before_retry=committed["entries"], restarted_retry_identical=True,
                        revoked_read_refused=True, revoked_retry_refused=True, revoked_write_refused=True,
                        final_history_unchanged=True),
        recovery=dict(entries=backup["entries"], restored=True, policy_absent=True,
                      serve_without_policy_refused=True, new_policy_revision=new_policy["revision"],
                      both_uid_retries_identical=True, correction_retry_identical=True,
                      backup_digest_matched=True, original_policy_unchanged=True),
        delta=dict(base_entries=delta["base_entries"], added_entries=delta["added_entries"],
                   channel_actions_refused=True, peer_owned_base_matched=True, private_delta_mode=True,
                   direct_backup_refused=True, direct_restore_refused=True, self_grant_refused=True,
                   policy_absent=True, serve_without_policy_refused=True, new_policy_revision=policy["revision"],
                   read_retry_refused=True, both_uid_retries_identical=True, correction_retry_identical=True,
                   backup_digest_matched=True, source_unchanged=True),
    )


def main():
    source = os.environ["GITHUB_SHA"]
    run, attempt = os.environ["GITHUB_RUN_ID"], os.environ["GITHUB_RUN_ATTEMPT"]
    assert source == subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    assert all(re.fullmatch("[1-9][0-9]*", value) for value in (run, attempt))
    assert CLI.is_file() and not CLI.is_symlink()
    digest = hashlib.sha256(CLI.read_bytes()).hexdigest()
    assert PEER_CUT.is_file() and not PEER_CUT.is_symlink()
    peer_digest = hashlib.sha256(PEER_CUT.read_bytes()).hexdigest()
    assert peer_digest == os.environ["RENTGEN_PEER_CUT_SHA256"]
    with sandbox() as container:
        handoff, controls = exercise(container, peer_digest)
    controls["quantity_transfer"] = transfer_race(container, handoff)
    original = controls["quantity_transfer"]
    moved = transfer_race(container, handoff, remap=True)
    assert {k: moved[k] for k in original} == dict(original, preserved_uids=False)
    controls["quantity_rebind"] = moved
    raw, backup, _, _, _, winner, _ = handoff
    assert (backup["sha256"], moved["final_sha256"]) == MOVE_SHA256[winner]
    with (OUT / "move-input.json").open("xb") as stream:
        stream.write(checked_move(raw, winner, final=False))
    del handoff
    assert hashlib.sha256(CLI.read_bytes()).hexdigest() == digest
    assert hashlib.sha256(PEER_CUT.read_bytes()).hexdigest() == peer_digest
    record = dict(schema=1, source=source, run=run, attempt=attempt, cli=digest, image=IMAGE,
                  scope="synthetic-linux-warehouse-users", controls=controls, native_session=False)
    with (OUT / "warehouse-users.json").open("x", encoding="utf-8") as handle:
        json.dump(record, handle, indent=2)
        handle.write("\n")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Assertions are required")
    main()
