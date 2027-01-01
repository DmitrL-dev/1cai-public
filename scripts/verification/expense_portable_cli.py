"""Compare the hosted Windows and macOS expense CLIs against this run's Linux bytes."""
from pathlib import Path
import hashlib
import json
import os
import platform
import re
import subprocess
import sys


# Explicit host selection. A native interpreter running under translation cannot
# turn the Intel check into an Apple Silicon receipt or the other way around.
HOSTS = {
    "windows-2022": ("Windows", "X64", "win32", "AMD64", "windows-x64"),
    "macos-26": ("macOS", "ARM64", "darwin", "arm64", "macos-arm64"),
    "macos-15": ("macOS", "ARM64", "darwin", "arm64", "macos-15-arm64"),
    "macos-15-intel": ("macOS", "X64", "darwin", "x86_64", "macos-x64"),
}


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def check_host(label, runner_os, runner_arch, system, machine, version=None, binary_arch=None):
    assert label in HOSTS, "HOST"
    target = HOSTS[label]
    assert (runner_os, runner_arch, system, machine) == target[:4], "HOST"
    if system == "darwin":
        major = label.split("-")[1]
        assert isinstance(version, str) and re.fullmatch(major + r"(?:\.[0-9]+){1,2}", version), "VERSION"
        assert binary_arch == machine, "BINARY"
    else:
        assert version is None and binary_arch is None, "HOST"
    return target[-1]


def host(label, exe):
    version = binary = None
    if sys.platform == "darwin":
        version = subprocess.check_output(["/usr/bin/sw_vers", "-productVersion"], timeout=10, text=True).strip()
        binary = subprocess.check_output(["/usr/bin/lipo", "-archs", exe], timeout=10, text=True).strip()
    target = check_host(label, os.environ["RUNNER_OS"], os.environ["RUNNER_ARCH"], sys.platform,
                        platform.machine(), version, binary)
    return target, version


def check_origin(local, source, run, attempt):
    assert __debug__
    assert type(local) is dict and type(local.get("schema")) is int and local["schema"] == 1, "REFERENCE"
    assert local.get("native_session") is False and local.get("scope") == "expense-local-replay", "REFERENCE"
    assert re.fullmatch("[0-9a-f]{40}", source) and re.fullmatch("[1-9][0-9]*", run), "SOURCE"
    assert re.fullmatch("[1-9][0-9]*", attempt), "ATTEMPT"
    assert (local["source"], local["run"], local["attempt"]) == (source, run, attempt), "REFERENCE"


def compare(exe, out, golden, target):
    def run(action, *rest):
        proc = subprocess.run([exe, action, "fixtures/expense.json", *rest], capture_output=True,
                              check=True, timeout=20)
        assert not proc.stderr
        return proc.stdout

    assert run("run-bsl") == run("run") == (golden / "actual.json").read_bytes()
    assert run("explain-bsl") == (golden / "explanation.json").read_bytes()
    assert run("debug-bsl", "6") == (golden / "debug.json").read_bytes()
    assert run("register", "0", "10") == (golden / "register.json").read_bytes()
    trial_input = Path("fixtures/trial.json")
    trial_path = golden / "trial.json"
    assert run("trial", trial_input) == trial_path.read_bytes()
    trial_copy = golden / "trial-copy.json"
    assert run("trial-copy", trial_path) == trial_copy.read_bytes()
    assert sha(trial_copy) == json.loads(trial_path.read_bytes())["trial_sha256"]
    baseline = json.loads(run("compare-stock-rule"))
    assert baseline["first"] is None and baseline["steps"] == 10
    rule = golden / "stock-rule.json"
    result = subprocess.run([exe, "compare-stock-rule", trial_copy], capture_output=True, check=True, timeout=20)
    assert not result.stderr and result.stdout == rule.read_bytes()
    comparison = json.loads(result.stdout)
    assert comparison["scenario_sha256"] == sha(trial_copy)
    assert comparison["status_changes"] == [6, 7] and comparison["movement_changes"] == [6, 7, 10]
    books = json.loads(run("compare-stock-register"))
    register = json.loads((golden / "register.json").read_bytes())
    assert books == dict(schema="rentgen.expense.stock-register/1", rule=baseline, original=register,
                         edited=register, reversal_changes=[])
    stock_register = golden / "stock-register.json"
    result = subprocess.run([exe, "compare-stock-register", trial_copy], capture_output=True, check=True, timeout=20)
    assert not result.stderr and result.stdout == stock_register.read_bytes()
    books = json.loads(result.stdout)
    assert books["rule"] == comparison and books["edited"] == register
    assert books["reversal_changes"] == [dict(step=10, document="RN-002", original=6, edited=7)]
    issued = subprocess.run([exe, "register", trial_copy, "0", "10"], capture_output=True, check=True, timeout=20)
    assert not issued.stderr and json.loads(issued.stdout) == books["original"]
    stock_steps = golden / "stock-steps.jsonl"
    executions = []
    for step in ("6", "7", "10"):
        result = subprocess.run([exe, "compare-stock-step", trial_copy, step],
                                capture_output=True, check=True, timeout=20)
        assert not result.stderr and json.loads(result.stdout)["step"] == int(step)
        executions.append(result.stdout)
    assert b"".join(executions) == stock_steps.read_bytes()
    stock_paths = golden / "stock-paths.jsonl"
    paths = []
    for row in executions:
        observation = json.loads(row)
        result = subprocess.run([exe, "compare-stock-path", trial_copy, str(observation["step"])],
                                capture_output=True, check=True, timeout=20)
        assert not result.stderr and json.loads(result.stdout)["comparison"] == observation
        paths.append(result.stdout)
    assert b"".join(paths) == stock_paths.read_bytes()
    workspace_input = Path("fixtures/workspace.json")
    workspace = golden / "workspace.json"
    result = subprocess.run([exe, "workspace", workspace_input], capture_output=True, check=True, timeout=20)
    assert not result.stderr and result.stdout == workspace.read_bytes()
    stale = json.loads(result.stdout)
    stale["correction"]["expected_revision"] = 2
    refused = subprocess.run([exe, "workspace", "-"], input=json.dumps(stale).encode(), capture_output=True, timeout=20)
    assert refused.returncode == 2 and not refused.stdout and refused.stderr == b"INVALID_WORKSPACE\n"
    history = golden / "advance-history.json"
    advanced = golden / "advanced-workspace.json"
    command = [exe, "advance-workspace", workspace_input]
    update = subprocess.run([*command, history], capture_output=True, check=True, timeout=20)
    assert not update.stderr and update.stdout == advanced.read_bytes()
    assert json.loads(update.stdout) == dict(json.loads(workspace.read_bytes()), scenario=json.loads(history.read_bytes()))
    conflict = json.loads(history.read_bytes())
    conflict["commands"][10]["document"] = "RN-003"
    refused = subprocess.run([*command, "-"], input=json.dumps(conflict).encode(), capture_output=True, timeout=20)
    assert refused.returncode == 2 and not refused.stdout and refused.stderr == b"WORKSPACE_REVISION_CHANGED\n"
    query_input = Path("fixtures/query.json")
    assert run("query", query_input) == (golden / "query.json").read_bytes()
    assert run("transfer-plan", "fixtures/expected.json", "SYNTH") == (golden / "transfer-plan.json").read_bytes()
    app = subprocess.run([exe, "describe"], capture_output=True, check=True, timeout=20)
    assert app.stdout == (golden / "application.json").read_bytes() and not app.stderr
    assert run("attest") == (golden / "replay-receipt.json").read_bytes()
    assert run("print-form", "9") == (golden / "print-form.json").read_bytes()
    assert json.loads(run("verify-receipt", golden / "replay-receipt.json")) == {"matched": True}
    change = Path("fixtures/correction.json")
    before = golden / "before-correction.json"
    corrected = subprocess.run([exe, "correct", before, change], capture_output=True,
                               check=True, timeout=20)
    assert not corrected.stderr and corrected.stdout == (golden / "corrected.json").read_bytes()
    large = dict(json.loads(change.read_bytes()), lines=[dict(sku="CABLE", milli=121000)])
    refused = subprocess.run([exe, "correct", before, "-"], input=json.dumps(large).encode(),
                             capture_output=True, timeout=20)
    assert refused.returncode == 2 and refused.stdout == b"" and refused.stderr == b"INSUFFICIENT_STOCK\n"
    assert (out / "NOTICES.txt").read_bytes() == (golden / "NOTICES.txt").read_bytes()
    result = subprocess.run([exe, "journal", "report", "unused"], capture_output=True, timeout=10)
    assert result.returncode == 2 and result.stdout == b"" and result.stderr == b"LINUX_JOURNAL_REQUIRED\n"
    assert not Path("unused").exists()
    return dict(schema=1, source=os.environ["GITHUB_SHA"], run=os.environ["GITHUB_RUN_ID"],
               attempt=os.environ["GITHUB_RUN_ATTEMPT"], platform=target,
               cli=sha(exe), report=sha(golden/"actual.json"), explanation=sha(golden/"explanation.json"),
               notices=sha(out/"NOTICES.txt"), debug=sha(golden/"debug.json"), register=sha(golden/"register.json"),
               query_input=sha(query_input), query=sha(golden/"query.json"),
               trial_input=sha(trial_input), trial=sha(trial_path), trial_copy=sha(trial_copy), stock_rule=sha(rule),
               stock_register=sha(stock_register), stock_steps=sha(stock_steps), stock_paths=sha(stock_paths),
               workspace_input=sha(workspace_input), workspace=sha(workspace),
               advance_history=sha(history), advanced_workspace=sha(advanced),
               transfer_plan=sha(golden/"transfer-plan.json"), print_form=sha(golden/"print-form.json"),
               replay_receipt=sha(golden/"replay-receipt.json"), application=sha(golden/"application.json"),
               change_sha256=sha(change), prefix_sha256=sha(before),
               corrected_sha256=sha(golden/"corrected.json"), correction_refused=True,
               identical=True, journal_refused=True, native_session=False)


def check_pins(doc, local):
    for key in ("explanation", "debug", "register", "query_input", "query", "trial_input", "trial",
                "trial_copy", "stock_rule", "stock_register", "stock_steps", "stock_paths", "workspace_input", "workspace", "advance_history", "advanced_workspace",
                "print_form", "replay_receipt", "application", "notices"):
        assert doc[key] == local[key], key
    for key in ("change", "prefix", "corrected"):
        assert doc[key + "_sha256"] == local[key], key


def check_dap(dap, local, pin, system):
    assert dap["scope"] == "expense-dap" and dap["native_session"] is False
    assert type(dap["schema"]) is int and dap["schema"] == 1
    for key in ("source", "run", "attempt", "scenario"):
        assert dap[key] == local[key], key
    assert dap["platform"] == system and dap["cli"] == pin, "ADAPTER"
    assert dap["module"] == local["client_module"] and dap["recording"] == local["debug"], "RECORDING"
    expected = dict(step=6, events=25, breakpoint_lines=[89, 89, 89, 92, 92, 93],
                    conditional=dict(lines=[89, 92], event_indexes=[16, 20, 23, 22, 23, 24, 23, 20], refused=4))
    for key, value in expected.items():
        assert json.dumps(dap[key], sort_keys=True) == json.dumps(value, sort_keys=True), key
    assert len(dap["checks"]) == len(set(dap["checks"])) == 24
    assert {"conditional_breakpoints", "conditional_reverse", "conditional_clear",
            "duplicate_field", "invalid_frame", "disconnect"} <= set(dap["checks"])


def drive_adapter(root, exe, output, local, pin):
    driver = root / "scripts/verification/expense_dap.py"
    subprocess.run([sys.executable, "-I", "-B", driver, exe, "rust/posting-core/fixtures/expense.json",
                    "6", output], cwd=root, check=True, timeout=120)
    check_dap(json.loads(output.read_bytes()), local, pin, sys.platform)
    assert sha(exe) == pin, "ADAPTER"


def main(label):
    if not __debug__:
        raise RuntimeError("Assertions are required")
    root = Path(__file__).resolve().parents[2]
    assert Path.cwd() == root / "rust/posting-core"
    out = root / "output"
    golden = out / "expense"
    exe = Path("target/release") / ("rentgen-expense.exe" if sys.platform == "win32" else "rentgen-expense")
    assert exe.is_file() and not exe.is_symlink()
    exe = exe.resolve(strict=True)
    target, version = host(label, exe)
    local = json.loads((golden / "verification.json").read_bytes())
    check_origin(local, os.environ["GITHUB_SHA"], os.environ["GITHUB_RUN_ID"], os.environ["GITHUB_RUN_ATTEMPT"])
    assert sha(Path("fixtures/expense.json")) == local["scenario"]
    assert sha(Path("fixtures/expected.json")) == local["expected"]
    assert json.loads((golden / "actual.json").read_bytes()) == json.loads(Path("fixtures/expected.json").read_bytes())
    pin = sha(exe)
    report = compare(exe, out, golden, target)
    assert report["cli"] == pin
    check_pins(report, local)
    name = "windows" if sys.platform == "win32" else target
    dap = out / ("dap-" + name + ".json")
    drive_adapter(root, exe, dap, local, pin)
    if version is not None:
        report.update(host_label=label, product_version=version, architecture=platform.machine(),
                      verifier=sha(Path(__file__)), reference=sha(golden / "verification.json"), dap=sha(dap))
    with (out / (name + "-cli.json")).open("x", encoding="utf-8") as stream:
        json.dump(report, stream)
    print("Expense CLI", target, pin, "matches", local["source"])


if __name__ == "__main__":
    main(*sys.argv[1:])
