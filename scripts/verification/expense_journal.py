"""Drive the release-mode CLI across process boundaries on an owned Linux fixture."""

from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
from threading import Barrier


ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "output/expense"
CLI = OUT / "rentgen-expense"
FIXTURE = ROOT / "rust/posting-core/fixtures"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def invoke(args, body=None, together=None):
    with subprocess.Popen(
        [CLI, *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE
    ) as process:
        try:
            if together is not None:
                together.wait(timeout=10)
            stdout, stderr = process.communicate(
                None if body is None else json.dumps(body).encode(), timeout=15
            )
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
        return process.returncode, stdout, stderr


def success(result):
    code, stdout, stderr = result
    assert code == 0 and not stderr and stdout.count(b"\n") == 1, (code, stderr[:100])
    return json.loads(stdout)


def race(action, path, inputs):
    barrier = Barrier(len(inputs))
    with ThreadPoolExecutor(max_workers=len(inputs)) as pool:
        jobs = [pool.submit(invoke, ["journal", action, path, "-"], body, barrier)
                for body in inputs]
        return [job.result() for job in jobs]


def main():
    source = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    assert __debug__ and source == os.environ["GITHUB_SHA"]
    expected = json.loads((FIXTURE / "expected.json").read_bytes())
    scenario = json.loads((FIXTURE / "expense.json").read_bytes())
    assert scenario == expected["scenario"] and len(scenario["commands"]) == 10
    query_file = FIXTURE / "query.json"
    request = json.loads(query_file.read_bytes())
    assert (request["after"], request["through"]) == (6, 8)
    initial = {**scenario, "commands": []}
    assert initial == json.loads((FIXTURE / "opening.json").read_bytes())
    history = []
    contention = []
    with tempfile.TemporaryDirectory(prefix="expense-", dir=os.environ["RUNNER_TEMP"]) as tmp:
        path = Path(tmp) / "example"
        created = race("init", path, [initial] * 4)
        winners = [success(result) for result in created if result[0] == 0]
        assert len(winners) == 1 and winners[0]["scenario"] == initial
        assert created.count((2, b"", b"ALREADY_EXISTS\n")) == 3
        for i, command in enumerate(scenario["commands"], 1):
            op = {"warehouse": initial["warehouse"], "request_id": "STEP-" + str(i), "command": command}
            if i == 1:
                assert op == json.loads((FIXTURE / "issue.json").read_bytes())
            reply = invoke(["journal", "apply", path, "-"], op)
            assert success(reply) == {
                "schema": "rentgen.expense.receipt/1", "request_id": op["request_id"],
                "position": i, "step": expected["trace"]["steps"][i - 1],
            }
            history.append((op, reply))
            if i == request["through"] - 1:
                # The exact same request becomes valid once step eight exists.
                prefix = digest(path / "history.json")
                read = ["journal", "query", path, "-"]
                assert invoke(read, request) == (2, b"", b"INVALID_RANGE\n")
                assert digest(path / "history.json") == prefix
                invalid = dict(request, through=i, text=request["text"] + ";")
                assert invoke(read, invalid) == (2, b"", b"INVALID_QUERY_SYNTAX\n")
                assert digest(path / "history.json") == prefix
        frozen = digest(path / "history.json")
        rows = invoke(["journal", "query", path, query_file])
        assert success(rows)["rows"] == [["CABLE", 107500, 7500, 12500, 112500]]
        assert digest(path / "history.json") == frozen
        for op, original in reversed(history):
            assert invoke(["journal", "apply", path, "-"], op) == original
        assert digest(path / "history.json") == frozen
        assert success(invoke(["journal", "report", path])) == expected
        exported = success(invoke(["journal", "export", path]))
        assert exported == scenario
        assert invoke(["query", "-", query_file], exported) == rows

        # Unlike a scenario export, an offline recovery must retain every
        # request identity, including the old business rejections.
        backup = Path(tmp) / "snapshot.json"
        backup_command = ["journal", "backup", path, backup]
        receipt = success(invoke(backup_command))
        pin = digest(backup)
        assert receipt == {"sha256": pin, "warehouse": initial["warehouse"],
                           "bytes": backup.stat().st_size, "entries": len(history)}
        restored = Path(tmp) / "restored"
        assert invoke(["journal", "restore", restored, backup, "0" * 64]) == (2, b"", b"BACKUP_MISMATCH\n")
        assert not restored.exists()
        restore = ["journal", "restore", restored, backup, pin]
        assert success(invoke(restore)) == expected
        assert invoke(restore) == invoke(backup_command) == (2, b"", b"ALREADY_EXISTS\n")
        for op, original in reversed(history):
            assert invoke(["journal", "apply", restored, "-"], op) == original
        assert invoke(["journal", "query", restored, "-"], request) == rows
        assert digest(restored / "history.json") == digest(path / "history.json") == frozen
        recovered = success(invoke(["journal", "export", restored]))
        assert recovered == scenario
        assert success(invoke(["run-bsl", "-"], recovered)) == expected
        register = (OUT / "register.json").read_bytes()
        for folder in [path, restored]:
            query = ["journal", "register", folder, "0", "10"]
            assert invoke(query) == (0, register, b"")
            assert invoke(["journal", "register", folder, "8", "7"]) == (2, b"", b"INVALID_RANGE\n")
            assert digest(folder / "history.json") == frozen
        assert digest(backup) == pin

        demo = Path(tmp) / "documented"
        for action, name in [("init", "opening"), ("apply", "issue"), ("apply", "issue"),
                             ("apply", "cancel"), ("apply", "issue")]:
            response = success(invoke(["journal", action, demo, FIXTURE / (name + ".json")]))
            if name == "issue":
                assert response == success(history[0][1])
        final = success(invoke(["journal", "report", demo]))["trace"]["steps"]
        assert len(final) == 2 and final[1]["revision"] == 2 and not final[1]["posted"]
        assert final[1]["balances"] == initial["opening"]

        last = {**initial, "opening": [{"sku": "CABLE", "milli": 1}]}
        for trial in range(6):
            other = Path(tmp) / f"race-{trial}"
            assert success(invoke(["journal", "init", other, "-"], last))["scenario"] == last
            commands = [
                {"warehouse": last["warehouse"], "request_id": f"ISSUE-{n}",
                 "command": {"op": "post", "document": f"RN-{n}", "expected_revision": 0,
                             "lines": last["opening"]}}
                for n in (0, 1)
            ]
            # Two different documents and four attempts to submit each one.
            results = race("apply", other, (commands if trial % 2 else commands[::-1]) * 4)
            assert results[:2] * 4 == results
            ordered = sorted((success(r) for r in results[:2]), key=lambda r: r["position"])
            assert [(r["position"], r["step"]["status"]) for r in ordered] == [
                (1, "OK"), (2, "INSUFFICIENT_STOCK")
            ]
            assert ordered[0]["step"]["movements"] == [{"sku": "CABLE", "delta_milli": -1}]
            assert ordered[1]["step"]["movements"] == []
            assert all(r["step"]["balances"] == [{"sku": "CABLE", "milli": 0}] for r in ordered)
            steps = success(invoke(["journal", "report", other]))["trace"]["steps"]
            assert steps == [r["step"] for r in ordered]
            contention.append({"trial": trial + 1, "attempts": len(results), "receipts": ordered})

    with (OUT / "journal.json").open("x", encoding="utf-8") as stream:
        json.dump({
            "schema": 1, "source": source, "run": os.environ["GITHUB_RUN_ID"],
            "attempt": os.environ["GITHUB_RUN_ATTEMPT"], "cli": digest(CLI),
            "scope": "synthetic-local-linux", "native_session": False,
            "initializations": len(created), "created": len(winners),
            "steps": len(history), "retried": len(history),
            "register_sha256": digest(OUT / "register.json"),
            "query_input_sha256": digest(query_file), "query_sha256": hashlib.sha256(rows[1]).hexdigest(),
            "query_checks": dict(export_match=True, restored_match=True, syntax_refused=True,
                                 future_range_refused=True, unchanged_history=True),
            "recovery": dict(backup=receipt, restored_history=frozen, identical_retries=len(history),
                             wrong_pin_refused=True, no_replacement=True, embedded_bsl_matched=True),
            "unchanged_history": frozen, "contention": contention,
        }, stream, indent=2)
        stream.write("\n")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Assertions are required")
    main()
