"""Verify a resumable transfer of the synthetic warehouse on a hosted Linux runner."""

from contextlib import ExitStack
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import select
import stat
import subprocess
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "output"
CLI = OUT / "expense/rentgen-expense"
PLAN = OUT / "expense/transfer-plan.json"
RESULT = OUT / "expense-transfer.json"
FIXTURES = ROOT / "rust/posting-core/fixtures"
SCENARIO, REPORT, QUERY = (FIXTURES / name for name in ("expense.json", "expected.json", "query.json"))
MAX_BYTES = 1024 * 1024
TIMEOUT = 20

# Each launcher acknowledges readiness, then waits on the same pipe. A single
# write releases all four before exec. The CLI itself accepts only file arguments.
GATE = """import os, sys
os.write(1, b'R')
if os.read(0, 1) != b'+':
    sys.exit(3)
os.execv(sys.argv[1], sys.argv[1:])
"""


def digest(raw):
    return sha256(raw).hexdigest()


def compact(value):
    return json.dumps(value, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode()


def line(value):
    return compact(value) + b"\n"


def read(path, private=False, limit=MAX_BYTES):
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as stream:
        info = os.fstat(stream.fileno())
        assert stat.S_ISREG(info.st_mode) and 0 < info.st_size <= limit
        if private:
            assert info.st_uid == os.geteuid() and info.st_nlink == 1 and stat.S_IMODE(info.st_mode) == 0o600
        raw = stream.read(limit + 1)
        assert len(raw) == info.st_size
        return raw


def private_dir(path):
    info = path.lstat()
    assert stat.S_ISDIR(info.st_mode) and stat.S_IMODE(info.st_mode) == 0o700 and info.st_uid == os.geteuid()
    return path


def directory_digest(path):
    info = private_dir(path).lstat()
    return digest(info.st_dev.to_bytes(8, "little") + info.st_ino.to_bytes(8, "little"))


def write(path, raw):
    with path.open("xb") as stream:
        os.fchmod(stream.fileno(), 0o600)
        stream.write(raw)
    return path


def stop(process):
    if process.poll() is None:
        process.kill()


def capture(argv, *, copies=1, error=None):
    """Drain both streams concurrently with a shared deadline and separate byte ceilings."""
    deadline = time.monotonic() + TIMEOUT

    def remaining():
        left = deadline - time.monotonic()
        if left <= 0:
            raise TimeoutError("transfer process deadline")
        return left

    with ExitStack() as stack:
        source = subprocess.DEVNULL
        if copies > 1:
            reader, writer = os.pipe()
            source = stack.enter_context(os.fdopen(reader, "rb"))
            release = stack.enter_context(os.fdopen(writer, "wb", buffering=0))
            argv = [sys.executable, "-I", "-B", "-c", GATE, *argv]
        processes = []
        buffers = {}
        for _ in range(copies):
            child = stack.enter_context(subprocess.Popen(
                argv, cwd=ROOT, stdin=source, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            ))
            stack.callback(stop, child)
            processes.append(child)
            buffers[child.stdout] = (bytearray(), MAX_BYTES)
            buffers[child.stderr] = (bytearray(), 256)
        if copies > 1:
            for child in processes:
                assert select.select([child.stdout], [], [], remaining())[0], "missing transfer contender"
                assert os.read(child.stdout.fileno(), 1) == b"R"
            assert release.write(b"+" * copies) == copies
            release.close()
        pending = set(buffers)
        while pending:
            ready = select.select(list(pending), [], [], remaining())[0]
            if not ready:
                raise TimeoutError("transfer output deadline")
            for stream in ready:
                data, limit = buffers[stream]
                part = os.read(stream.fileno(), min(65536, limit + 1 - len(data)))
                if not part:
                    pending.remove(stream)
                data.extend(part)
                assert len(data) <= limit, "transfer output exceeds limit"
        outputs = []
        for child in processes:
            status = child.wait(timeout=remaining())
            out, err = (bytes(buffers[s][0]) for s in (child.stdout, child.stderr))
            if error:
                assert (status, out, err) == (2, b"", error.encode("ascii") + b"\n"), (error, status, len(err))
            else:
                assert status == 0 and not err, (status, len(err))
            outputs.append(out)
        return outputs


def run(*args, error=None):
    raw, = capture([CLI, *args], error=error)
    if error:
        return None
    value = json.loads(raw)
    assert line(value) == raw, "expected one compact JSON record with LF"
    return value


def transfer(path, pin, through, *, scenario=SCENARIO, report=REPORT, run_id="SYNTH"):
    return ["journal", "transfer", path, scenario, report, run_id, pin, str(through)]


def progress(pin, through, start, already=False):
    return line(dict(schema="rentgen.expense.transfer-progress/1", plan_sha256=pin, through=through,
                     steps=10, resumed_from=start, published=through == 10, already_published=already))


def prepare(scenario, expected, history):
    proof = run("attest", SCENARIO)
    assert proof["scenario_sha256"] == digest(compact(scenario))
    assert proof["report_sha256"] == digest(compact(expected))
    plan = dict(schema="rentgen.expense.transfer/1", run_id="SYNTH",
                scenario_file_sha256=digest(read(SCENARIO)), report_file_sha256=digest(read(REPORT)),
                warehouse=scenario["warehouse"], steps=10, rejected=5, products=4, documents=2,
                movements=12, reversals=[[8, 1], [10, 7]], attestation=proof,
                history_sha256=digest(compact(history)))
    raw, = capture([CLI, "transfer-plan", SCENARIO, REPORT, "SYNTH"])
    assert raw == read(PLAN) == line(plan)
    return plan, digest(raw)


def checkpoint(target, pin, history, through):
    destination = digest(os.fsencode(target.name))
    stage = private_dir(target.parent / f".expense-transfer-{destination}")
    if through < len(history["entries"]):
        assert not os.path.lexists(target) and not os.path.lexists(stage / "publication.json")
        run("journal", "report", target, error="UNSAFE_JOURNAL")
    path = stage / "checkpoint.json"
    saved = dict(schema="rentgen.expense.checkpoint/1", parent_sha256=directory_digest(target.parent),
                 destination_sha256=destination, plan_sha256=pin, through=through,
                 history=dict(history, entries=history["entries"][:through]))
    assert read(path, private=True) == line(saved)
    return path


def check_publication(live, pin, history):
    parent = live.parent
    saved = checkpoint(live, pin, history, 10)
    stage = saved.parent
    marker = dict(schema="rentgen.expense.origin/1", plan_sha256=pin,
                  destination_sha256=digest(os.fsencode(live.name)), parent_sha256=directory_digest(parent),
                  journal_sha256=directory_digest(live))
    assert read(live / "transfer.json", private=True) == line(marker)
    final = stage / "publication.json"
    raw = read(final, private=True)
    name = json.loads(raw)["temporary_name"]
    match = re.fullmatch(r"\.expense-init-([1-9][0-9]{0,9})-(0|[1-9][0-9]{0,2})", name)
    assert match and int(match[1]) <= 2**32 - 1 and int(match[2]) < 128
    publication = dict(schema="rentgen.expense.publication/1", plan_sha256=pin,
                       checkpoint_sha256=digest(read(saved, private=True)), temporary_name=name,
                       marker_sha256=digest(line(marker)))
    assert raw == line(publication) and set(parent.iterdir()) == {stage, live}
    assert set(stage.iterdir()) == {saved, final}
    return marker, saved, final


def reject_incomplete_publication(live, pin, history):
    marker, saved, final = check_publication(live, pin, history)
    stage = saved.parent
    files = (live / "history.json", live / "transfer.json")
    frozen = {path: read(path, private=True) for path in (saved, final, *files)}
    # Hide each original once. A retry cannot recreate evidence from the live
    # journal, or repair inconsistent evidence while acknowledging a retry.
    for path in (stage, saved, final):
        held = live.parent.parent / f"held-{path.name}"
        path.rename(held)
        run(*transfer(live, pin, 10), error="TRANSFER_CONFLICT")
        assert not os.path.lexists(path)
        if path != stage:
            value = json.loads(frozen[path])
            changes = [frozen[path] + b"\n"]
            if path == saved:
                value["through"] = 9
                value["history"]["entries"].pop()
                changes.append(line(value))
            else:
                for field in ("plan_sha256", "checkpoint_sha256", "marker_sha256"):
                    changes.append(line(dict(value, **{field: "0" * 64})))
                changes.append(line(dict(value, temporary_name=".expense-init-1-128")))
            for index, changed in enumerate(changes):
                write(path, changed)
                run(*transfer(live, pin, 10), error="TRANSFER_CONFLICT")
                assert read(path, private=True) == changed
                path.rename(held.with_suffix(f".rejected-{index}"))
        held.rename(path)
        assert all(read(file, private=True) == data for file, data in frozen.items())

    # Publication consumed the recorded temporary name. Moving the resulting
    # journal elsewhere must not authorize another publication to the old name.
    moved = live.with_name("moved")
    live.rename(moved)
    run(*transfer(live, pin, 10), error="TRANSFER_CONFLICT")
    assert not os.path.lexists(live) and set(live.parent.iterdir()) == {stage, moved}
    assert directory_digest(moved) == marker["journal_sha256"]
    # Same parent, name, stage and bytes, but a different journal inode.
    live.mkdir(mode=0o700)
    assert directory_digest(live) != marker["journal_sha256"]
    for file in files:
        write(file, frozen[file])
    run(*transfer(live, pin, 10), error="TRANSFER_CONFLICT")
    assert all(read(file, private=True) == data for file, data in frozen.items())
    live.rename(live.parent.parent / "rejected-copy")
    moved.rename(live)
    assert capture([CLI, *transfer(live, pin, 10)]) == [progress(pin, 10, 10, True)]
    assert all(read(file, private=True) == data for file, data in frozen.items())
    assert check_publication(live, pin, history) == (marker, saved, final)
    return marker


def publish(root, pin, history, expected):
    parent = root / "publication"
    parent.mkdir(mode=0o700)
    live = private_dir(parent) / "live"
    bad = json.loads(read(REPORT))
    bad["trace"]["steps"][5]["status"] = "OK"
    changed = write(root / "changed.json", line(bad))
    bad_input = json.loads(read(SCENARIO))
    bad_input["commands"][0]["lines"][0]["milli"] += 1
    edited = write(root / "edited.json", line(bad_input))
    malformed = write(root / "incomplete.json", b"{")
    for scenario, report, error in [(SCENARIO, changed, "TRANSFER_MISMATCH"),
                                    (edited, REPORT, "TRANSFER_MISMATCH"),
                                    (SCENARIO, malformed, "INVALID_REPORT"),
                                    (malformed, REPORT, "INVALID_SCENARIO")]:
        run("transfer-plan", scenario, report, "SYNTH", error=error)
        run(*transfer(live, pin, 10, scenario=scenario, report=report), error=error)
    for wrong in ["0" * 64, "invalid", digest(read(PLAN)[:-1])]:
        run(*transfer(live, wrong, 7), error="TRANSFER_PIN_MISMATCH")
    run(*transfer(live, pin, 11), error="INVALID_STEP")
    assert not any(parent.iterdir())

    assert capture([CLI, *transfer(live, pin, 7)]) == [progress(pin, 7, 0)]
    checkpoint(live, pin, history, 7)
    # Even a semantically identical report with different bytes requires a
    # new pin and cannot adopt the existing prefix under that new pin.
    other = write(root / "compact.json", line(expected))
    alternate = digest(line(run("transfer-plan", SCENARIO, other, "SYNTH")))
    assert alternate != pin
    compact_input = write(root / "compact-input.json", line(expected["scenario"]))
    run(*transfer(live, pin, 8, scenario=compact_input), error="TRANSFER_PIN_MISMATCH")
    run(*transfer(live, pin, 8, report=other), error="TRANSFER_PIN_MISMATCH")
    run(*transfer(live, alternate, 8, report=other), error="TRANSFER_CONFLICT")
    other_run = digest(line(run("transfer-plan", SCENARIO, REPORT, "OTHER")))
    run(*transfer(live, other_run, 8, run_id="OTHER"), error="TRANSFER_CONFLICT")
    checkpoint(live, pin, history, 7)
    for start in (7, 8):
        assert capture([CLI, *transfer(live, pin, 8)]) == [progress(pin, 8, start)]
        checkpoint(live, pin, history, 8)
    run(*transfer(live, pin, 7), error="TRANSFER_CONFLICT")
    checkpoint(live, pin, history, 8)

    command = [CLI, *transfer(live, pin, 10)]
    replies = capture(command, copies=4)
    committed, replayed = progress(pin, 10, 8), progress(pin, 10, 10, True)
    assert replies.count(committed) == 1 and replies.count(replayed) == 3
    marker = reject_incomplete_publication(live, pin, history)
    run(*transfer(live, alternate, 10, report=other), error="TRANSFER_CONFLICT")
    # A foreign journal with the same basename must not acquire a new stage.
    clone = root / "copied" / live.name
    clone.parent.mkdir(mode=0o700)
    clone.mkdir(mode=0o700)
    raw = read(live / "history.json", private=True)
    copied = write(private_dir(clone) / "history.json", raw)
    stamp = write(clone / "transfer.json", line(marker))
    run(*transfer(clone, pin, 10), error="TRANSFER_CONFLICT")
    assert set(clone.parent.iterdir()) == {clone}
    assert read(stamp, private=True) == line(marker) and read(copied, private=True) == raw
    return live


def reject_edited_prefix(root, pin, history):
    # Keep this intentionally damaged checkpoint separate from the real publication.
    target = root / "different"
    assert capture([CLI, *transfer(target, pin, 7)]) == [progress(pin, 7, 0)]
    saved = checkpoint(target, pin, history, 7)
    # A byte-identical checkpoint with the same destination name in a
    # different private parent must not be adopted.
    other = root / "another-parent"
    other.mkdir(mode=0o700)
    copy = private_dir(other) / saved.parent.name
    copy.mkdir(mode=0o700)
    raw = read(saved, private=True)
    cloned = write(private_dir(copy) / saved.name, raw)
    run(*transfer(other / target.name, pin, 10), error="TRANSFER_CONFLICT")
    assert not os.path.lexists(other / target.name) and read(cloned, private=True) == raw
    modified = json.loads(read(saved, private=True))
    modified["history"]["entries"][0]["command"]["lines"][0]["milli"] += 1
    changed = line(modified)
    with saved.open("r+b") as stream:
        stream.write(changed)
        stream.truncate()
    run(*transfer(target, pin, 10), error="TRANSFER_CONFLICT")
    assert not os.path.lexists(target) and read(saved, private=True) == changed


def verify_journal(path, expected, history, operations, query):
    journal = private_dir(path) / "history.json"
    identity = journal.lstat()
    frozen = read(journal, private=True)
    assert frozen == line(dict(history=history, sha256=digest(compact(history))))
    run("journal", "permissions", path, error="NO_ACCESS_POLICY")
    assert not os.path.lexists(path / "access.json")
    assert run("journal", "report", path) == expected
    assert run("journal", "export", path) == expected["scenario"]
    assert capture([CLI, "journal", "query", path, QUERY]) == [line(query)]
    steps = expected["trace"]["steps"]
    assert len(history["entries"]) == len(steps) == len(operations)
    for i in reversed(range(len(steps))):
        receipt = dict(schema="rentgen.expense.receipt/1", request_id=history["entries"][i]["request_id"],
                       position=i + 1, step=steps[i])
        assert line(run("journal", "apply", path, operations[i])) == line(receipt)
        # A retry may sync the directory, but must not publish a new inode.
        assert os.path.samestat(identity, journal.lstat())
    assert read(journal, private=True) == frozen
    return digest(frozen)


def reject_conflict(path, request):
    journal = path / "history.json"
    identity = journal.lstat()
    frozen = read(journal, private=True)
    run("journal", "apply", path, request, error="REQUEST_CONFLICT")
    assert os.path.samestat(identity, journal.lstat()) and read(journal, private=True) == frozen


def backup(path, dest, history):
    summary = run("journal", "backup", path, dest)
    raw = read(dest, private=True)
    assert raw == line(dict(schema="rentgen.expense.backup/1", history=history, sha256=digest(compact(history))))
    pin = digest(raw)
    assert summary == dict(sha256=pin, bytes=len(raw), warehouse=history["initial"]["warehouse"],
                           entries=len(history["entries"]))
    run("journal", "backup", path, dest, error="ALREADY_EXISTS")
    return pin


def active_form(live, scenario):
    # The original line order differs from the SKU order of the printed totals.
    form = line(dict(schema="rentgen.expense.print-form/1", warehouse=scenario["warehouse"],
                     document="RN-001", revision=3, issued_at=9, verified_through=10,
                     scenario_sha256=digest(compact(scenario)), lines=scenario["commands"][8]["lines"],
                     totals=[dict(sku="CABLE", milli=2500), dict(sku="SOCKET", milli=6000)]))
    assert capture([CLI, "print-form", SCENARIO, "9"]) == [form]
    assert capture([CLI, "journal", "print-form", live, "9"]) == [form]
    return form


def compare_backups(base_backup, current_backup, replayed, register):
    base, base_pin = base_backup
    current, current_pin = current_backup
    inputs = {base: base_pin, current: current_pin, replayed: current_pin}
    before = {path: path.lstat() for path in (*inputs, base.parent)}

    def compare(left, right, *, error=None):
        raw, = capture([CLI, "journal", "compare-backups", *left, *right], error=error)
        # Reads may update atime. Neither success nor refusal may rewrite an
        # input, replace its inode or create files beside the three backups.
        for path, original in before.items():
            now = path.lstat()
            assert os.path.samestat(original, now) and original.st_ctime_ns == now.st_ctime_ns
        assert all(digest(read(path, private=True)) == pin for path, pin in inputs.items())
        return raw

    expected = dict(schema="rentgen.expense.backup-comparison/1", warehouse=register["warehouse"],
                    base_sha256=base_pin, current_sha256=current_pin, base_entries=11, current_entries=12)
    missing = dict(step=12, document="RN-003", op="post", revision=1, status="OK", posted=True)
    extended = compare(base_backup, current_backup)
    assert extended == line(dict(expected, status="extended", missing=[missing], register=register))
    identical = compare(current_backup, (replayed, current_pin))
    assert identical == line(dict(expected, base_sha256=current_pin, base_entries=12,
                                  status="identical", missing=[], register=None))
    compare(current_backup, base_backup, error="BACKUP_REVERSED")
    compare((base, current_pin), current_backup, error="BACKUP_MISMATCH")
    compare(base_backup, (current, base_pin), error="BACKUP_MISMATCH")
    return dict(base_entries=11, current_entries=12, extended_sha256=digest(extended),
                identical_sha256=digest(identical), reverse_refused=True, pin_refused=True, inputs_unchanged=True)


def continued_recovery(root, live, restored, final_backup, report, history, operations, query, latest):
    """Post after a delta restore, then repeat from a separate full restore at step 11."""
    final, final_pin = final_backup
    warehouse = report["scenario"]["warehouse"]
    source_id, restored_id = directory_digest(live), directory_digest(restored)
    assert source_id != restored_id
    assert len(operations) == 11 and digest(read(live / "history.json", private=True)) == latest
    origin = read(live / "transfer.json", private=True)
    # The lines on paper retain the original order. The register must instead
    # combine the two cable lines into one movement, with all four balances.
    lines = [dict(sku="SOCKET", milli=3000), dict(sku="CABLE", milli=1250), dict(sku="CABLE", milli=2500)]
    totals = [dict(sku="CABLE", milli=3750), dict(sku="SOCKET", milli=3000)]
    command = dict(op="post", document="RN-003", expected_revision=0, lines=lines)
    op = dict(warehouse=warehouse, request_id="AFTER-RESTORE", command=command)
    request = write(root / "request-12.json", line(op))
    # Same totals, different document lines. This cannot replay the receipt.
    conflict = write(root / "conflict-12.json", line(dict(op, command=dict(command, lines=totals))))
    stock = [("CABLE", 120000, 3750, 116250), ("SOCKET", 40000, 3000, 37000),
             ("SWITCH", 24000, 0, 24000), ("DUCT", 75000, 0, 75000)]
    movements = [dict(sku=sku, delta_milli=-issued) for sku, _, issued, _ in stock if issued]
    step = dict(document="RN-003", op="post", revision=1, posted=True, status="OK", movements=movements,
                balances=[dict(sku=sku, milli=closing) for sku, _, _, closing in stock])
    receipt = line(dict(schema="rentgen.expense.receipt/1", request_id=op["request_id"], position=12, step=step))
    scenario = dict(report["scenario"], commands=[*report["scenario"]["commands"], command])
    updated = dict(scenario=scenario, trace=dict(report["trace"], steps=[*report["trace"]["steps"], step]))
    current = dict(history, entries=[*history["entries"], op])
    register = dict(schema="rentgen.expense.register/1", warehouse=warehouse, after=11, through=12,
                    opening_count=4, posted=1, cancelled=0, rejected=0,
                    balances=[dict(sku=sku, opening_milli=opening, issued_milli=issued,
                                   returned_milli=0, closing_milli=closing)
                              for sku, opening, issued, closing in stock],
                    movements=[dict(step=12, document="RN-003", revision=1, op="post",
                                    **movement, reverses_step=None) for movement in movements])
    interval = write(root / "query-12.json", line(dict(json.loads(read(QUERY)), after=11, through=12)))
    rows = dict(query, after=11, through=12, rows=[["CABLE", 120000, 3750, 0, 116250]])
    form = line(dict(schema="rentgen.expense.print-form/1", warehouse=warehouse, document="RN-003",
                     revision=1, issued_at=12, verified_through=12, scenario_sha256=digest(compact(scenario)),
                     lines=lines, totals=totals))
    sample = write(root / "scenario-12.json", line(scenario))
    assert capture([CLI, "print-form", sample, "12"]) == [form]

    def post(path):
        assert capture([CLI, "journal", "apply", path, request]) == [receipt]
        # Every invocation starts a new CLI. Verify the exact on-disk history
        # before replaying request 12 first, then all eleven earlier receipts.
        frozen = verify_journal(path, updated, current, [*operations, request], query)
        reject_conflict(path, conflict)
        assert capture([CLI, "journal", "register", path, "11", "12"]) == [line(register)]
        assert capture([CLI, "journal", "query", path, interval]) == [line(rows)]
        assert capture([CLI, "journal", "print-form", path, "12"]) == [form]
        run("journal", "print-form", path, "9", error="POSTING_REVERSED")
        assert digest(read(path / "history.json", private=True)) == frozen
        return frozen

    newer = post(restored)
    saved = root / "continued.json"
    saved_pin = backup(restored, saved, current)
    assert newer != latest and saved_pin != final_pin
    # An older backup must never replace the newer store. Retain both while
    # proving a return to the exact eleven-entry backup in a fresh directory.
    newer_file = restored / "history.json"
    preserved = newer_file.lstat()
    run("journal", "restore", restored, final, final_pin, error="ALREADY_EXISTS")
    rollback = root / "rollback-11"
    run("journal", "restore", rollback, final, saved_pin, error="BACKUP_MISMATCH")
    assert not os.path.lexists(rollback)
    assert run("journal", "restore", rollback, final, final_pin) == report
    assert directory_digest(rollback) not in (source_id, restored_id)
    assert verify_journal(rollback, report, history, operations, query) == latest
    run("journal", "print-form", rollback, "9", error="POSTING_REVERSED")
    run("journal", "print-form", rollback, "12", error="INVALID_STEP")
    run("journal", "query", rollback, interval, error="INVALID_RANGE")
    assert digest(read(newer_file, private=True)) == newer
    assert post(rollback) == newer
    replayed = root / "replayed-12.json"
    assert backup(rollback, replayed, current) == saved_pin
    assert read(replayed, private=True) == read(saved, private=True)
    return_check = compare_backups(final_backup, (saved, saved_pin), replayed, register)
    assert directory_digest(live) == source_id and directory_digest(restored) == restored_id
    assert all(not os.path.lexists(path / "access.json") for path in (live, restored, rollback))
    assert all(not os.path.lexists(path / "transfer.json") for path in (restored, rollback))
    assert digest(read(live / "history.json", private=True)) == latest
    assert read(live / "transfer.json", private=True) == origin
    assert os.path.samestat(preserved, newer_file.lstat()) and digest(read(newer_file, private=True)) == newer
    assert digest(read(final, private=True)) == final_pin
    return dict(from_entries=11, entries=12, document=step["document"], revision=step["revision"],
                movements=len(movements), closing_milli={sku: closing for sku, _, _, closing in stock},
                retries=12, receipt_sha256=digest(receipt), print_form_sha256=digest(form), backup_sha256=saved_pin,
                restart_retry_identical=True, request_conflict_refused=True, replacement_refused=True,
                rollback_entries=11, rollback_backup_sha256=final_pin, rollback_replay_identical=True,
                newer_unchanged=True, source_unchanged=True), return_check


def delta_recovery(root, live, base_backup, final_backup, report, history, operations, query, latest):
    base, base_pin = base_backup
    final, final_pin = final_backup
    path = root / "delta.json"
    run("journal", "backup-delta", live, final, final_pin, path, error="DELTA_EMPTY")
    assert not os.path.lexists(path)
    create = ["journal", "backup-delta", live, base, base_pin, path]
    receipt = run(*create)
    raw = read(path, private=True)
    pin = digest(raw)
    warehouse = history["initial"]["warehouse"]
    expected = dict(schema="rentgen.expense.delta/1", base_sha256=base_pin, final_sha256=final_pin,
                    warehouse=warehouse, base_entries=10, history_schema=history["schema"],
                    tail=[history["entries"][10]])
    assert raw == line(expected)
    assert receipt == dict(schema="rentgen.expense.delta-receipt/1", sha256=pin, bytes=len(raw),
                           base_sha256=base_pin, final_sha256=final_pin, warehouse=warehouse,
                           base_entries=10, added_entries=1, entries=11)
    run(*create, error="ALREADY_EXISTS")

    # A valid later full backup is not the base. A valid outer digest alone
    # cannot authorize a delta that reconstructs the wrong final backup.
    restored = root / "recovered-delta"
    damaged = line(dict(expected, final_sha256=base_pin))
    wrong = write(root / "wrong-final.json", damaged)
    for first, trusted, suffix, checksum, error in [
        (final, final_pin, path, pin, "BASE_MISMATCH"),
        (base, base_pin, path, digest(raw[:-1]), "DELTA_MISMATCH"),
        (base, base_pin, wrong, digest(damaged), "CORRUPT_DELTA"),
    ]:
        run("journal", "restore-delta", restored, first, trusted, suffix, checksum, error=error)
        assert not os.path.lexists(restored)
    restore = ["journal", "restore-delta", restored, base, base_pin, path, pin]
    assert run(*restore) == report
    run(*restore, error="ALREADY_EXISTS")
    run("journal", "print-form", restored, "9", error="POSTING_REVERSED")
    assert verify_journal(restored, report, history, operations, query) == latest
    reproduced = root / "from-delta.json"
    assert backup(restored, reproduced, history) == final_pin
    checked = read(reproduced, private=True)
    assert checked == read(final, private=True) and digest(checked) == final_pin
    continued, return_check = continued_recovery(root, live, restored, final_backup, report, history,
                                                 operations, query, latest)
    assert digest(read(base, private=True)) == base_pin and read(path, private=True) == raw
    rejected = sum(step["status"] != "OK" for step in report["trace"]["steps"])
    assert len(operations) == 11 and rejected == 5
    delta = dict(base_entries=10, added_entries=1, entries=11, retries=len(operations), rejected_retries=rejected,
                 sha256=pin, bytes=len(raw), base_sha256=base_pin, final_sha256=final_pin,
                 full_backup_identical=True, empty_refused=True, wrong_base_refused=True,
                 wrong_pin_refused=True, corrupt_refused=True, replacement_refused=True)
    return delta, continued, return_check


def recovery(root, live, pin, plan, expected, history, query):
    operations = [write(root / f"request-{i}.json", line(op)) for i, op in enumerate(history["entries"], 1)]
    original = verify_journal(live, expected, history, operations, query)
    assert run("journal", "attest", live) == plan["attestation"]
    collision = dict(history["entries"][0], command=history["entries"][6]["command"])
    reject_conflict(live, write(root / "collision.json", line(collision)))
    first = root / "first.json"
    first_pin = backup(live, first, history)

    # Cancel the posting from step nine. The stock must return to the original
    # quantities, but the eleventh receipt and revision must survive recovery.
    scenario = expected["scenario"]
    form = active_form(live, scenario)
    command = dict(op="cancel", document="RN-001", expected_revision=3, lines=[])
    step = dict(document="RN-001", op="cancel", revision=4, posted=False, status="OK",
                movements=[dict(sku="CABLE", delta_milli=2500), dict(sku="SOCKET", delta_milli=6000)],
                balances=scenario["opening"])
    op = dict(warehouse=scenario["warehouse"], request_id="AFTER-TRANSFER", command=command)
    extra = write(root / "extra.json", line(op))
    current = dict(history, entries=[*history["entries"], op])
    updated = dict(scenario=dict(scenario, commands=[*scenario["commands"], command]),
                   trace=dict(expected["trace"], steps=[*expected["trace"]["steps"], step]))
    assert run("journal", "apply", live, extra) == dict(
        schema="rentgen.expense.receipt/1", request_id=op["request_id"], position=11, step=step)
    after = write(root / "after-cancel.json", line(updated["scenario"]))
    run("print-form", after, "9", error="POSTING_REVERSED")
    run("journal", "print-form", live, "9", error="POSTING_REVERSED")
    register = run("journal", "register", live, "10", "11")
    assert [(move["step"], move["reverses_step"]) for move in register["movements"]] == [(11, 9), (11, 9)]
    latest = verify_journal(live, updated, current, [*operations, extra], query)
    assert latest != original
    run(*transfer(live, pin, 10), error="TRANSFER_CONFLICT")
    run("journal", "restore", live, first, first_pin, error="ALREADY_EXISTS")
    assert digest(read(live / "history.json", private=True)) == latest
    second = root / "second.json"
    second_pin = backup(live, second, current)
    assert first_pin != second_pin

    for path, trusted, report, entries, files, frozen in [
        (first, first_pin, expected, history, operations, original),
        (second, second_pin, updated, current, [*operations, extra], latest),
    ]:
        restored = root / f"recovered-{len(files)}"
        run("journal", "restore", restored, path, "0" * 64, error="BACKUP_MISMATCH")
        assert not os.path.lexists(restored)
        assert run("journal", "restore", restored, path, trusted) == report
        run("journal", "restore", restored, path, trusted, error="ALREADY_EXISTS")
        if path == first:
            assert capture([CLI, "journal", "print-form", restored, "9"]) == [form]
        else:
            run("journal", "print-form", restored, "9", error="POSTING_REVERSED")
        # A restored journal, even with identical requests, is not a transfer destination.
        run(*transfer(restored, pin, 10), error="TRANSFER_CONFLICT")
        assert verify_journal(restored, report, entries, files, query) == frozen
        assert digest(read(path, private=True)) == trusted
    delta, continued, return_check = delta_recovery(root, live, (first, first_pin), (second, second_pin),
                                                    updated, current, [*operations, extra], query, latest)
    assert digest(read(live / "history.json", private=True)) == latest
    recovered = dict(backup_sha256=first_pin, updated_backup_sha256=second_pin,
                     history_file_sha256=original, updated_history_file_sha256=latest,
                     restored_entries=[10, 11], restored_retries=[10, 11], latest_reversal=[11, 9],
                     wrong_pin_refused=True, replacement_refused=True, changed_transfer_refused=True)
    printed = dict(issued_at=9, verified_through=10, sha256=digest(form), journal_matched=True,
                   first_restore_matched=True, reversed_at=11, reversed_print_refused=True,
                   print_refused_after_full_restore=True, print_refused_after_delta_restore=True)
    return recovered, delta, printed, continued, return_check


def main():
    env = os.environ
    assert sys.platform == "linux" and os.geteuid() != 0 and Path.cwd() == ROOT
    assert env["GITHUB_ACTIONS"] == "true" and env["RUNNER_ENVIRONMENT"] == "github-hosted"
    source, run_id, attempt = env["GITHUB_SHA"], env["GITHUB_RUN_ID"], env["GITHUB_RUN_ATTEMPT"]
    assert re.fullmatch("[a-f0-9]{40}", source) and all(re.fullmatch("[1-9][0-9]*", n) for n in (run_id, attempt))
    assert capture(["git", "rev-parse", "HEAD"]) == [source.encode() + b"\n"]
    assert not os.path.lexists(RESULT)
    cli = digest(read(CLI, limit=64 * MAX_BYTES))
    assert cli == env["RENTGEN_CLI_SHA256"]
    scenario, expected = (json.loads(read(path)) for path in (SCENARIO, REPORT))
    assert expected["scenario"] == scenario and len(scenario["commands"]) == 10
    assert sum(step["status"] != "OK" for step in expected["trace"]["steps"]) == 5
    history = dict(schema="rentgen.expense.history/1", initial=dict(scenario, commands=[]),
                   entries=[dict(warehouse=scenario["warehouse"], request_id=f"MIG-SYNTH-{i:02}", command=cmd)
                            for i, cmd in enumerate(scenario["commands"], 1)])
    plan, pin = prepare(scenario, expected, history)
    # Both intervals share this independently specified result shape.
    query = dict(schema="rentgen.expense.rows/1", warehouse=scenario["warehouse"], table="Обороты",
                 after=6, through=8,
                 columns=[dict(name="Товар", kind="sku"), dict(name="НачальныйОстаток", kind="milli"),
                          dict(name="Расход", kind="milli"), dict(name="Возврат", kind="milli"),
                          dict(name="КонечныйОстаток", kind="milli")],
                 rows=[["CABLE", 107500, 7500, 12500, 112500]])
    assert capture([CLI, "query", SCENARIO, QUERY]) == [line(query)]
    with tempfile.TemporaryDirectory(prefix="expense-transfer-", dir=env["RUNNER_TEMP"]) as tmp:
        root = private_dir(Path(tmp))
        reject_edited_prefix(root, pin, history)
        live = publish(root, pin, history, expected)
        recovered, delta, printed, continued, return_check = recovery(root, live, pin, plan, expected, history, query)
    assert digest(read(CLI, limit=64 * MAX_BYTES)) == cli and digest(read(PLAN)) == pin
    record = dict(
        schema=1, scope="synthetic-expense-transfer-linux", source=source, run=run_id, attempt=attempt,
        cli=cli, plan_sha256=pin, native_session=False,
        scenario_file_sha256=plan["scenario_file_sha256"], report_file_sha256=plan["report_file_sha256"],
        history_sha256=plan["history_sha256"], attestation_sha256=digest(line(plan["attestation"])),
        query_input_sha256=digest(read(QUERY)), query_sha256=digest(line(query)),
        steps=10, rejected=5, products=4, documents=2, movements=12, reversals=plan["reversals"],
        through=[7, 8, 8, 10], resumed_from=[0, 7, 8, 8], partial_hidden=True,
        contention=dict(attempts=4, publications=1, already_published=3),
        checks=dict(plan_matched=True, pin_refused=True, mismatched_report_refused=True, edited_input_refused=True,
                    different_plan_refused=True, edited_checkpoint_refused=True, copied_checkpoint_refused=True,
                    copied_journal_refused=True, rewind_refused=True, publication_matched=True,
                    missing_stage_refused=True, missing_checkpoint_refused=True, missing_publication_refused=True,
                    changed_final_checkpoint_refused=True, changed_publication_refused=True,
                    moved_journal_refused=True, foreign_journal_no_stage=True,
                    exact_publish_retry=True, report_matched=True, export_matched=True, query_matched=True,
                    retries=10, rejected_retries=5, request_conflict_refused=True, no_access_policy=True),
        recovery=recovered, delta=delta, print_form=printed, continued=continued, return_check=return_check,
    )
    write(RESULT, json.dumps(record, indent=2).encode() + b"\n")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Assertions are required")
    main()
