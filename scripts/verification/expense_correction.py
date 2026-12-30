"""Check a correction across release-mode CLI processes and retained bytes."""

from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Barrier

from expense_journal import CLI, FIXTURE, OUT, digest, invoke, success


def refused(code):
    return 2, b"", code.encode("ascii") + b"\n"


def stamp(path):
    history = path / "history.json"
    info = history.stat()
    return info.st_ino, info.st_mtime_ns, digest(history)


def attested(path):
    exported = invoke(["journal", "export", path])
    scenario = success(exported)
    proof = invoke(["journal", "attest", path])
    assert proof == invoke(["attest", "-"], scenario)
    # Digest the typed CLI output without its final LF, not the fixture text.
    pin = hashlib.sha256(exported[1][:-1]).hexdigest()
    assert pin == success(proof)["scenario_sha256"]
    return scenario, pin, exported[1]


def exercise(root):
    path = root / "journal"
    success(invoke(["journal", "init", path, FIXTURE / "opening.json"]))
    original = success(invoke(["journal", "apply", path, FIXTURE / "issue.json"]))
    assert original["position"] == 1 and original["step"]["revision"] == 1
    assert original["step"]["balances"][0] == {"sku": "CABLE", "milli": 107500}
    before, base, raw = attested(path)
    prefix = OUT / "before-correction.json"
    with prefix.open("xb") as handle:
        handle.write(raw)
    change = json.loads((FIXTURE / "correction.json").read_bytes())
    pre = stamp(path)

    def command(request="FIX", pin=base, folder=path):
        return ["journal", "correct", folder, request, pin, "-"]

    for args, code in (
        (command(pin="0" * 64), "STALE_SCENARIO"),
        (command(pin=base[:-1]), "INVALID_SCENARIO_HASH"),
        (command(pin="A" * 64), "INVALID_SCENARIO_HASH"),
        (command("A" * 31), "INVALID_REQUEST_ID"),
        (command("a"), "INVALID_REQUEST_ID"),
        (command(""), "INVALID_REQUEST_ID"),
        (["correct", "-", "-"], "USAGE: rentgen-expense --help"),
    ):
        assert invoke(args, change) == refused(code), code
    code, out, error = invoke(command()[:-1])
    assert code == 2 and not out and error.startswith(b"USAGE: journal ") and b"correct DIR" in error
    assert stamp(path) == pre
    for patch, code in (
        ({"lines": [{"sku": "CABLE", "milli": 121000}]}, "INSUFFICIENT_STOCK"),
        ({"lines": [{"sku": "OTHER", "milli": 1}]}, "UNKNOWN_SKU"),
        ({"document": "RN-NEW", "expected_revision": 0}, "NOT_POSTED"),
        ({"expected_revision": 0}, "STALE_REVISION"),
        ({"warehouse": "OTHER"}, "WAREHOUSE_MISMATCH"),
        ({"request_id": "X"}, "INVALID_CORRECTION"),
        ({"lines": []}, "INVALID_CORRECTION"),
        ({"document": "X" * 16385}, "INVALID_CORRECTION"),
    ):
        body = {**change, **patch}
        assert invoke(command(), body) == invoke(["correct", prefix, "-"], body) == refused(code), code
        assert stamp(path) == pre
    assert attested(path)[0] == before
    corrected = invoke(["correct", prefix, "-"], change)
    assert corrected == invoke(["correct", "-", FIXTURE / "correction.json"], before)
    report = success(corrected)
    assert corrected == invoke(["run-bsl", "-"], report["scenario"])
    steps = report["trace"]["steps"]
    assert [(s["op"], s["status"], s["revision"], s["posted"]) for s in steps] == [
        ("post", "OK", 1, True), ("cancel", "OK", 2, False), ("post", "OK", 3, True)]
    assert steps[1]["balances"] == before["opening"]
    assert [b["milli"] for b in steps[2]["balances"]] == [5000, 36000, 24000, 75000]
    with (OUT / "corrected.json").open("xb") as handle:
        handle.write(corrected[1])

    # All eight processes refer to the same verified scenario. Four retry each
    # intent, the two different request IDs compete for the very same prefix.
    barrier = Barrier(8)
    with ThreadPoolExecutor(max_workers=8) as pool:
        jobs = [pool.submit(invoke, command(name), change, barrier) for name in ["FIX", "ALT"] * 4]
        results = [job.result() for job in jobs]
    assert results[:2] * 4 == results and results.count(refused("STALE_SCENARIO")) == 4
    winner, = [result for result in results[:2] if result[0] == 0]
    receipt = success(winner)
    rid = receipt["request_id"]
    assert rid in {"FIX", "ALT"} and invoke(["journal", "report", path]) == corrected
    written = stamp(path)
    scenario, pin, _ = attested(path)
    assert scenario == report["scenario"] and pin != base
    assert receipt == {
        "schema": "rentgen.expense.correction/1", "request_id": rid,
        "base_sha256": base, "scenario_sha256": pin,
        "cancel": dict(schema="rentgen.expense.receipt/1", position=2, request_id=rid + "-C", step=steps[1]),
        "post": dict(schema="rentgen.expense.receipt/1", position=3, request_id=rid + "-P", step=steps[2]),
    }
    turnover = success(invoke(["journal", "register", path, "1", "3"]))
    assert turnover["balances"][0] == dict(sku="CABLE", opening_milli=107500, issued_milli=115000,
                                           returned_milli=12500, closing_milli=5000)
    assert {m["reverses_step"] for m in turnover["movements"] if m["op"] == "cancel"} == {1}
    assert invoke(command(rid), change) == winner
    assert invoke(command(rid, pin), change) == refused("REQUEST_CONFLICT")
    assert invoke(command(rid), dict(change, lines=change["lines"][::-1])) == refused("REQUEST_CONFLICT")
    assert stamp(path) == written

    # Issue a further successful command. Neither a retry after that command
    # nor an offline restore may recalculate the receipt from this later state.
    op = dict(warehouse=change["warehouse"], request_id="NEXT",
              command=dict(op="cancel", document=change["document"], expected_revision=3, lines=[]))
    assert success(invoke(["journal", "apply", path, "-"], op))["step"]["revision"] == 4
    saved = root / "backup.json"
    backup = success(invoke(["journal", "backup", path, saved]))
    assert digest(saved) == backup["sha256"] and backup["entries"] == 4
    restored = root / "restored"
    assert invoke(["journal", "restore", restored, saved, backup["sha256"]]) == invoke(["journal", "report", path])
    for location in (path, restored):
        state = stamp(location)
        assert invoke(command(rid, folder=location), change) == winner
        assert attested(location)[0]["commands"] == scenario["commands"] + [op["command"]]
        assert stamp(location) == state
    assert stamp(path)[2] == stamp(restored)[2]
    return dict(attempts=8, duplicate_successes=3, stale=4, rejected_unchanged=True, restored_retry=True,
                register=turnover, receipt=receipt, corrected_sha256=digest(OUT / "corrected.json"),
                prefix_sha256=digest(prefix), change_sha256=digest(FIXTURE / "correction.json"))


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Assertions are required")
    with TemporaryDirectory(prefix="expense-correction-", dir=os.environ["RUNNER_TEMP"]) as tmp:
        result = exercise(Path(tmp))
    record = dict(schema=1, source=os.environ["GITHUB_SHA"], run=os.environ["GITHUB_RUN_ID"],
                  attempt=os.environ["GITHUB_RUN_ATTEMPT"], cli=digest(CLI),
                  scope="synthetic-linux-atomic-correction", native_session=False, **result)
    with (OUT / "correction-journal.json").open("x", encoding="utf-8") as handle:
        json.dump(record, handle, indent=2)
        handle.write("\n")
