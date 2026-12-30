"""Compare the two ways to read one product's 64 movements on a hosted Linux runner."""
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import signal
import stat
from statistics import median
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import get_clock_info, perf_counter_ns


ROOT = Path(__file__).resolve().parents[2]
CLI = ROOT / "output/expense/rentgen-expense"
OUTPUT = ROOT / "output/query-cost.json"
TIME = Path("/usr/bin/time")
COMMANDS = {
    "register": ["register", "scenario.json", "0", "64"],
    "query": ["query", "scenario.json", "query.json"],
}
METRICS = ("process_wall_ns", "consumer_wall_ns", "wall_ns", "peak_rss_kib", "stdout_bytes")
SKU = "SKU-17"
WAREHOUSE = "BENCH"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def encode(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode()


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def inputs():
    opening = [dict(sku=f"SKU-{i:02}", milli=100_000 + i) for i in range(1, 33)]
    commands = []
    for n in range(1, 33):
        # Reverse document order to distinguish it from the register's opening order.
        lines = [dict(sku=f"SKU-{i:02}", milli=1000 * n + 10 * i + 5) for i in range(32, 0, -1)]
        doc = f"RN-{n:03}"
        commands.append(dict(document=doc, op="post", expected_revision=0, lines=lines))
        commands.append(dict(document=doc, op="cancel", expected_revision=1, lines=[]))
    scenario = dict(schema="rentgen.expense/1", warehouse=WAREHOUSE, opening=opening, commands=commands)
    query = dict(schema="rentgen.expense.query/1", after=0, through=64, parameters={"Товар": SKU},
                 text="ВЫБРАТЬ Шаг, Документ, Действие, Количество, ОтменяетШаг ИЗ Движения "
                      "ГДЕ Товар = &Товар УПОРЯДОЧИТЬ ПО Шаг УБЫВ")
    return {"scenario.json": encode(scenario), "query.json": encode(query)}


def oracle():
    # Closed form for SKU-17, independent of either CLI response and the client filter.
    rows = []
    for n in range(32, 0, -1):
        rows.append([2 * n, f"RN-{n:03}", "cancel", 1000 * n + 175, 2 * n - 1])
        rows.append([2 * n - 1, f"RN-{n:03}", "post", -(1000 * n + 175), None])
    columns = [dict(name=name, kind=kind) for name, kind in (
        ("Шаг", "step"), ("Документ", "document"), ("Действие", "action"),
        ("Количество", "milli"), ("ОтменяетШаг", "origin"),
    )]
    query = dict(schema="rentgen.expense.rows/1", warehouse=WAREHOUSE, table="Движения",
                 after=0, through=64, columns=columns, rows=rows)

    balances, movements = [], []
    for i in range(1, 33):
        total = 528_000 + 32 * (10 * i + 5)
        balances.append(dict(sku=f"SKU-{i:02}", opening_milli=100_000 + i, issued_milli=total,
                             returned_milli=total, closing_milli=100_000 + i))
    for step in range(1, 65):
        n, post = (step + 1) // 2, step % 2 == 1
        for i in range(1, 33):
            qty = 1000 * n + 10 * i + 5
            movements.append(dict(step=step, document=f"RN-{n:03}", revision=1 if post else 2,
                                  op="post" if post else "cancel", sku=f"SKU-{i:02}",
                                  delta_milli=-qty if post else qty, reverses_step=None if post else step - 1))
    register = dict(schema="rentgen.expense.register/1", warehouse=WAREHOUSE, after=0, through=64,
                    opening_count=32, posted=32, cancelled=32, rejected=0,
                    balances=balances, movements=movements)
    return encode(rows), {"register": encode(register) + b"\n", "query": encode(query) + b"\n"}


def consume(path, raw, expected, rows):
    # Exact compact wire bytes also reject duplicated keys, extra rows, floats
    # and boolean-for-integer substitutions that Python equality could miss.
    require(raw == expected, "unexpected CLI response")
    data = json.loads(raw)
    if path == "register":
        selected = [[m["step"], m["document"], m["op"], m["delta_milli"], m["reverses_step"]]
                    for m in data["movements"] if m["sku"] == SKU]
        selected.sort(key=lambda row: row[0], reverse=True)
    else:
        selected = data["rows"]
    require(len(selected) == 64 and encode(selected) == rows, "incorrect projected rows")


def peak(stderr):
    match = re.fullmatch(rb"rss_kib=([1-9][0-9]{0,14})\n", stderr)
    require(match, "missing or malformed process RSS")
    return int(match[1])


def order(index):
    return ["query", "register"] if index % 2 else ["register", "query"]


def timeout(_signal, _frame):
    raise TimeoutError("expense CLI watchdog")


def measure(work, path, expected, rows):
    command = [TIME, "-f", "rss_kib=%M", CLI, *COMMANDS[path]]
    start = perf_counter_ns()
    with subprocess.Popen(command, cwd=work, env={"LC_ALL": "C"}, start_new_session=True,
                          stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
        # A blocking wait avoids Python's timeout polling delay on a short command.
        signal.alarm(15)
        try:
            raw, stderr = proc.communicate()
        except TimeoutError:
            os.killpg(proc.pid, signal.SIGKILL)
            raise
        finally:
            signal.alarm(0)
    received = perf_counter_ns()
    require(proc.returncode == 0, "expense CLI failed")
    consume(path, raw, expected, rows)
    done = perf_counter_ns()
    sample = dict(process_wall_ns=received - start, consumer_wall_ns=done - received,
                  wall_ns=done - start, peak_rss_kib=peak(stderr), stdout_bytes=len(raw))
    require(all(value > 0 for value in sample.values()), "empty measurement")
    require(sample["peak_rss_kib"] * 1024 <= os.sysconf("SC_PHYS_PAGES") * os.sysconf("SC_PAGE_SIZE"),
            "impossible process RSS")
    return sample


def summarize(pairs):
    require(len(pairs) == 6, "missing pairs")
    for index, pair in enumerate(pairs):
        require(pair["order"] == order(index), "wrong pair order")
        for path in COMMANDS:
            sample = pair[path]
            require(all(type(sample[k]) is int and 0 < sample[k] < 2**53 for k in METRICS)
                    and sample["wall_ns"] == sample["process_wall_ns"] + sample["consumer_wall_ns"]
                    and sample["stdout_bytes"] == pairs[0][path]["stdout_bytes"], "invalid sample")
    medians = {path: {k: median(pair[path][k] for pair in pairs) for k in METRICS} for path in COMMANDS}
    paired = {}
    for k in METRICS:
        delta = [pair["query"][k] - pair["register"][k] for pair in pairs]
        paired[k] = dict(median_query_minus_register=median(delta), query_lower=sum(d < 0 for d in delta),
                         equal=delta.count(0), query_higher=sum(d > 0 for d in delta))
    return medians, paired


def verify_cli(pin):
    info = CLI.lstat()
    require(CLI.resolve() == CLI and stat.S_ISREG(info.st_mode) and stat.S_IMODE(info.st_mode) == 0o755
            and 0 < info.st_size <= 64 * 1024**2 and digest(CLI.read_bytes()) == pin, "wrong CLI")


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, timeout=10)


def main():
    env = os.environ
    require(not sys.argv[1:] and sys.platform == "linux" and platform.machine() == "x86_64"
            and os.getuid() != 0 and env.get("GITHUB_ACTIONS") == "true"
            and env.get("RUNNER_OS") == "Linux" and env.get("RUNNER_ARCH") == "X64", "host")
    source, pin = env["GITHUB_SHA"], env["RENTGEN_CLI_SHA256"]
    run, attempt = env["GITHUB_RUN_ID"], env["GITHUB_RUN_ATTEMPT"]
    require(re.fullmatch("[a-f0-9]{40}", source) and re.fullmatch("[a-f0-9]{64}", pin)
            and all(re.fullmatch("[1-9][0-9]*", v) for v in (run, attempt)), "context")
    script = Path(__file__).resolve()
    verifier = git("show", f"{source}:{script.relative_to(ROOT)}")
    head, tree = git("rev-parse", "HEAD", "HEAD^{tree}").decode().splitlines()
    require(head == source and script.read_bytes() == verifier, "checkout")
    verify_cli(pin)
    require(not OUTPUT.exists(), "receipt already exists")
    files = inputs()
    rows, expected = oracle()
    pairs = []
    signal.signal(signal.SIGALRM, timeout)
    with TemporaryDirectory(prefix="expense-query-", dir=env["RUNNER_TEMP"]) as folder:
        work = Path(folder)
        for name, raw in files.items():
            with (work / name).open("xb") as stream:
                stream.write(raw)
        for path in COMMANDS:
            measure(work, path, expected[path], rows)  # one verified warm-up per path
        for index in range(6):
            pair = {"order": order(index)}
            for path in pair["order"]:
                pair[path] = measure(work, path, expected[path], rows)
            pairs.append(pair)
        require(all((work / name).read_bytes() == raw for name, raw in files.items()), "changed inputs")
    verify_cli(pin)
    medians, paired = summarize(pairs)
    receipt = dict(
        schema=1, scope="expense-query-cost-linux-x64", source=source, tree=tree, run=run, attempt=attempt,
        cli_sha256=pin, verifier_sha256=digest(verifier), timer_sha256=digest(TIME.read_bytes()),
        scenario_sha256=digest(files["scenario.json"]), request_sha256=digest(files["query.json"]),
        rows_sha256=digest(rows), stdout_sha256={path: digest(raw) for path, raw in expected.items()},
        host=dict(os=sys.platform, arch=platform.machine(), kernel=platform.release(),
                  python=platform.python_version(), clock=get_clock_info("perf_counter").implementation,
                  logical_cpus=len(os.sched_getaffinity(0)), image=env.get("ImageVersion")),
        workload=dict(steps=64, products=32, movements=2048, selected_sku=SKU,
                      selected_rows=64, order="step descending", query=json.loads(files["query.json"])),
        method=dict(commands=COMMANDS, verified_warmups_per_path=1,
                    process="fresh /usr/bin/time and CLI, same input files, both pipes drained",
                    consumer="Python exact wire check, JSON decode, register filter/project/sort, exact row check",
                    wall="process plus consumer", peak_rss="GNU time %M per CLI in KiB, excludes Python"),
        pairs=pairs, medians=medians, paired=paired,
    )
    with OUTPUT.open("x", encoding="utf-8") as stream:
        json.dump(receipt, stream, ensure_ascii=False, indent=2, allow_nan=False)
        stream.write("\n")


if __name__ == "__main__":
    main()
