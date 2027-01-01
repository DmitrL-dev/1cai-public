"""Hosted experiment with a synthetic installed project and three real Cargo builds.

Keep the registry, profile, source, binaries and protocol transcript private.
Only the small checked projection below belongs in development evidence.
"""
from base64 import b64encode
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory

PRODUCT = Path("rust/posting-core")
CHECK = Path("integrations/expense-bsl/ExpenseDemo/Forms/Check")
MODULE = CHECK / "Ext/Form/Module.bsl"
OWNER = Path("rust/workbench-runtime/tests/fixtures/expense-owner.xml")
RELATIVE = "DataProcessors/ExpenseDemo/Forms/Check/Ext/Form/Module.bsl"
OPS = ("660c10f5-b3b7-4c5b-8a9e-e9785eb6af29", "55963bad-de60-44bd-89a9-5d91a89cf853")
DRAFT = "73115a9a-95e4-4829-9589-fd7f0646571a"
STAMP = "RENTGEN_EXPENSE_BUILD_INPUTS"
DENIED = "DAP_INPUT_MISMATCH"


def digest(raw):
    return sha256(raw).hexdigest()


def canonical(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()


def identifier(**fields):
    return digest(canonical(fields))


def file_hash(path):
    assert path.is_file() and not path.is_symlink()
    return digest(path.read_bytes())


def field(name):
    value = name.encode()
    return len(value).to_bytes(4, "little") + value


def source_set(peers, snapshot_input_id):
    stream = b"rentgen.retained-sources-v1\0" + (1).to_bytes(4, "little")
    stream += field("base") + field("designer_xml")
    for path, raw in sorted(peers.items()):
        stream += field(path) + len(raw).to_bytes(8, "little") + sha256(raw).digest()
    fields = dict(schema=1, scope="retained-sources-v1", layers=1, files=4,
                  other_bytes=sum(map(len, peers.values())), other_sha256=digest(stream),
                  snapshot_input_id=snapshot_input_id)
    return dict(fields, source_set_id=identifier(**fields))


def fixture_sources(root):
    processor = "base/DataProcessors/ExpenseDemo"
    form = processor + "/Forms/Check"
    peers = {processor + ".xml": (root / OWNER).read_bytes(),
             form + ".xml": (root / CHECK.with_suffix(".xml")).read_bytes(),
             form + "/Ext/Form.xml": (root / CHECK / "Ext/Form.xml").read_bytes()}
    original = (root / MODULE).read_bytes()
    assert original.startswith(b"\xef\xbb\xbf") and b"\r" not in original and original.endswith(b"\n")
    lines = original.splitlines(keepends=True)
    assert lines[30] == b"// rentgen.expense.logic.begin\n"
    amount = "Сумма + Позиция.milli".encode()
    assert lines[88].count(amount) == 1
    lines[88] = lines[88].replace(amount, amount + b" + 1")
    lines.insert(30, b"\n")
    edited = b"".join(lines)
    return peers, original, edited


def module_keys(slot, inventory, proposal, revision, raw):
    draft = None
    module = slot
    if revision:
        draft = dict(draft_id=DRAFT, revision=revision, operation_id=OPS[revision - 1], sha256=digest(raw))
        module = identifier(schema=1, kind="rentgen.draft-module", draft=draft,
                            snapshot_input_id=slot, proposal_content_id=proposal)
    build = identifier(schema=1, kind="rentgen.build-inputs", source_set_id=inventory["source_set_id"],
                       module_input_id=module)
    return draft, module, build


def expected_inputs(root, snapshot):
    # Independent of the Rust reader. Reconstruct the input keys from the
    # checkout, the three fixed XML peers and the new capture's own identity.
    assert set(snapshot) == {"snapshot_id", "project_id", "manifest_hash"}
    assert all(re.fullmatch("[0-9a-f]{64}", snapshot[k]) for k in ("snapshot_id", "manifest_hash"))
    assert re.fullmatch("[0-9a-f-]{36}", snapshot["project_id"])
    processor = "base/DataProcessors/ExpenseDemo"
    form = processor + "/Forms/Check"
    peers, original, edited = fixture_sources(root)
    ref = dict(snapshot=snapshot, layer_id="base", relative_path=RELATIVE, raw_sha256=digest(original))

    def descriptor(path, name, kind, uid):
        return dict(path=path, name=name, kind=kind, uuid=uid, sha256=digest(peers[path]))

    identity = dict(project_id=snapshot["project_id"], snapshot=snapshot["snapshot_id"],
                    path="base/" + RELATIVE, sha256=digest(original), source_format="designer_xml", encoding="xml",
                    object=descriptor(form + ".xml", "Check", "Form", "64dafa4c-8255-4057-85be-ba7cded0ffab"),
                    owner=descriptor(processor + ".xml", "ExpenseDemo", "DataProcessor",
                                     "3a8e4b90-5962-4a96-8e83-a49e7d629375"))
    slot = identifier(schema=1, kind="rentgen.snapshot-module", identity=identity)
    inventory = source_set(peers, slot)
    verification = dict(schema=1, scope="verified-retained-sources-v1", source_set_id=inventory["source_set_id"],
                        files=4, bytes=inventory["other_bytes"] + len(original), module_bytes=len(original),
                        live_verified=False, write_allowed=False)
    proposal = identifier(domain="rentgen.source-proposal", schema_version=1, source_ref=ref,
                          original=dict(raw_sha256=digest(original), size_bytes=len(original)),
                          replacement=dict(raw_sha256=digest(edited), size_bytes=len(edited),
                                           base64=b64encode(edited).decode("ascii")),
                          policy=dict(encoding="utf-8", bom=True, newline="lf",
                                      original_final_newline=True, replacement_final_newline=True))
    result = []
    for revision, raw in enumerate((original, edited, edited)):
        selection = dict(source_ref=ref, identity=identity, source_set=inventory, snapshot_input_id=slot)
        draft, module, build = module_keys(slot, inventory, proposal, revision, raw)
        if revision:
            selection.update(draft=draft, proposal_content_id=proposal)
        proof = dict(schema=1, scope="retained-input-verification-v1", verification=verification,
                     selected_snapshot=snapshot["snapshot_id"], origin="draft" if revision else "snapshot",
                     revision=revision or None, editor="read_only", save_unresolved=False,
                     saved_sha256=digest(raw), saved_bytes=inventory["other_bytes"] + len(raw),
                     module_input_id=module, build_inputs_id=build, live_verified=False, write_allowed=False)
        result.append((dict(selection=selection, proof=proof), raw))
    return result


def dap_frame(sequence, name, arguments):
    payload = canonical(dict(type="request", seq=sequence, command=name, arguments=arguments))
    return f"Content-Length: {len(payload)}\r\n\r\n".encode() + payload


def transcript(wire):
    assert len(wire) <= 131072
    messages = []
    while wire:
        header, sep, wire = wire.partition(b"\r\n\r\n")
        match = re.fullmatch(rb"Content-Length: ([1-9][0-9]{0,5})", header)
        assert sep and match
        count = int(match[1])
        assert 0 < count <= len(wire)
        message = json.loads(wire[:count])
        messages.append(message)
        assert message["seq"] == len(messages)
        wire = wire[count:]
    return messages


def runtime_env():
    env = {"LANG": "C.UTF-8", "TZ": "UTC"}
    if sys.platform == "win32":
        env["SYSTEMROOT"] = os.environ["SYSTEMROOT"]
    return env


def native_filename(name):
    return name + ".exe" if sys.platform == "win32" else name


def execute(binary, args, temp, *, expected=0, data=b""):
    # Run a new process without Cargo's build environment or the original project.
    result = subprocess.run([binary, *args], input=data, capture_output=True, timeout=20,
                            cwd=temp, env=runtime_env())
    assert result.returncode == expected and not result.stderr, (args[0], result.returncode)
    return result.stdout


def inspect_stack(binary, scenario, proof, other, raw, cwd):
    build, sha = proof["build_inputs_id"], digest(raw)
    shift = int(proof["origin"] == "draft")
    source = dict(name="Module.bsl", path="/Module.bsl", sourceReference=1,
                  checksums=[dict(algorithm="SHA256", checksum=sha)], adapterData=dict(buildInputsId=build))
    stale = dict(source, adapterData=dict(buildInputsId=other))
    pins = dict(stopOnEntry=True, rentgenWaitForModel=True, scenarioSha256=file_hash(scenario), sourceSha256=sha)
    point = 89 + shift
    commands = [
        ("initialize", dict(adapterID="rentgen-expense")),
        ("launch", pins),
        ("launch", dict(pins, buildInputsId=other)),
        ("launch", dict(pins, buildInputsId=build)),
        ("loadedSources", {}),
        ("setBreakpoints", dict(source=stale, breakpoints=[dict(line=point)])),
        ("setBreakpoints", dict(source=source, breakpoints=[dict(line=point)])),
        ("configurationDone", {}),
        ("source", dict(sourceReference=1, source=stale)),
        ("source", dict(sourceReference=1, source=source)),
        ("rentgenModelReady", dict(sourceSha256=sha, buildInputsId=other)),
        ("rentgenModelReady", dict(sourceSha256=sha, buildInputsId=build)),
        ("stackTrace", dict(threadId=1)),
        ("continue", dict(threadId=1)),
        ("stackTrace", dict(threadId=1)),
        ("disconnect", {}),
    ]
    wire = b"".join(dap_frame(i, *cmd) for i, cmd in enumerate(commands, 1))
    messages = transcript(execute(binary, ["dap", scenario, "1"], cwd, data=wire))
    failures = {2: DENIED, 3: DENIED, 6: "DAP_STALE_REFERENCE", 9: "DAP_STALE_REFERENCE", 11: DENIED}
    replies = {}
    events = []
    for msg in messages:
        if msg["type"] == "event":
            events.append(msg)
            continue
        index = msg["request_seq"]
        assert msg["type"] == "response" and 1 <= index <= len(commands) and index not in replies
        assert msg["command"] == commands[index - 1][0]
        if index in failures:
            assert msg["success"] is False and msg["message"] == failures[index] and "body" not in msg
        else:
            assert msg["success"] is True
        replies[index] = msg
    assert list(replies) == [1, 2, 3, 5, 6, 7, 8, 4, 9, 10, 11, 12, 13, 14, 15, 16]
    assert [event["event"] for event in events] == ["initialized", "loadedSource", "stopped", "stopped"]
    assert events[1]["body"] == {"reason": "new", "source": source}
    assert replies[3]["seq"] < events[0]["seq"] < events[1]["seq"] < replies[5]["seq"]
    assert events[2]["body"]["reason"] == "entry" and replies[12]["seq"] < events[2]["seq"] < replies[13]["seq"]
    assert events[3]["body"]["reason"] == "breakpoint" and events[3]["body"]["hitBreakpointIds"] == [point]
    assert replies[14]["seq"] < events[3]["seq"] < replies[15]["seq"]
    assert replies[5]["body"]["sources"] == [source]
    assert replies[7]["body"]["breakpoints"] == [dict(verified=True, line=point, id=point, source=source)]
    assert replies[10]["body"]["content"].encode() == raw
    stacks = []
    for index, line in ((13, 67 + shift), (15, point)):
        stack = replies[index]["body"]
        frames = stack["stackFrames"]
        assert stack["totalFrames"] == len(frames) == 2 and all(f["source"] == source for f in frames)
        assert [f["name"] for f in frames] == ["ПрименитьКоманду", "РассчитатьШаги"]
        assert [f["line"] for f in frames] == [line, 48 + shift]
        stacks.append([f["line"] for f in frames])
    observed = json.loads(execute(binary, ["explain-bsl", scenario], cwd, expected=shift))
    assert observed["source"]["sha256"] == sha and observed["matched"] is (shift == 0)
    assert observed["path"] == ("$.trace.steps[0].balances[0].milli" if shift else None)
    balance = observed["report"]["trace"]["steps"][0]["balances"][0]
    assert balance["sku"] == "CABLE" and balance["milli"] == 107500 - 2 * shift
    return dict(stacks=stacks, stock_milli=balance["milli"], ledger_matches=observed["matched"],
                refusals=list(failures.values()), other_build_inputs_id=other, transcript_sha256=digest(canonical(messages)))


def cargo(stage, target, stamp):
    switches = ["cargo", "+1.92.0", "build", "--offline", "--locked", "--bin", "rentgen-expense",
                "--message-format=json-render-diagnostics", "--manifest-path", PRODUCT / "Cargo.toml"]
    env = dict(os.environ, CARGO_TARGET_DIR=str(target), CARGO_INCREMENTAL="0",
               CARGO_NET_OFFLINE="true", CARGO_PROFILE_DEV_DEBUG="0", **{STAMP: stamp})
    output = subprocess.check_output(switches, cwd=stage, timeout=150, env=env)
    rows = [json.loads(line) for line in output.splitlines()]
    assert rows[-1] == {"reason": "build-finished", "success": True}
    built, = [r for r in rows if r["reason"] == "compiler-artifact"
              and r["target"]["name"] == "rentgen-expense" and r.get("executable")]
    binary = target / "debug" / native_filename("rentgen-expense")
    assert built["fresh"] is False and Path(built["executable"]) == binary
    return binary


def from_core(temp, wheel, scanner, library, helper):
    python = temp / "env/bin/python"
    subprocess.run([sys.executable, "-I", "-B", "-m", "venv", temp / "env"],
                   cwd=temp, timeout=90, check=True)
    subprocess.run([python, "-I", "-B", "-m", "pip", "--isolated", "--disable-pip-version-check",
                    "install", "--quiet", "--no-index", "--no-deps", "--no-cache-dir", wheel],
                   cwd=temp, check=True, timeout=60)
    inputs = temp / "project"
    cmd = [helper, "--saved-expense", python, scanner, file_hash(scanner), library, file_hash(library), inputs]
    data = json.loads(subprocess.check_output(cmd, timeout=180, cwd=temp))
    assert set(data) == {"inputs", "detached"} and data["detached"] is True
    assert all(not (inputs / path).exists() for path in ("source", "bsl-scan", "preview"))
    rows = data["inputs"]
    observed = rows[0]["selection"]["source_ref"]["snapshot"]
    expected = expected_inputs(Path.cwd(), observed)
    assert len(rows) == len(expected) == 3
    for i, (row, (exact, raw)) in enumerate(zip(rows, expected)):
        assert canonical(row["selection"]) == canonical(exact["selection"]), ("selection", i)
        assert canonical(row["proof"]) == canonical(exact["proof"]), ("verification", i)
        assert (inputs / f"saved-{i}.bsl").read_bytes() == raw
    return rows


def observe(stage, temp, inputs, *, editor=False):
    target = temp / "objects"
    slot = stage / MODULE
    scenario = stage / PRODUCT / "fixtures/expense.json"
    builds = []
    for i, row in enumerate(inputs):
        raw = (temp / f"project/saved-{i}.bsl").read_bytes()
        pin = row["proof"]
        assert digest(raw) == pin["saved_sha256"]
        if i < 2:
            slot.write_bytes(raw)
        else:
            # Same bytes. Cargo must recompile for the new operation alone.
            assert slot.read_bytes() == raw
        stamp = f"v1:{pin['build_inputs_id']}:{digest(raw)}"
        binary = cargo(stage, target, stamp)
        executable = file_hash(binary)
        if editor:
            # Only retain the exact binaries tested here. The next Cargo invocation
            # replaces its output, even when the text of the source does not change.
            program = temp / native_filename(f"program-{i}")
            with program.open("xb") as file:
                file.write(binary.read_bytes())
                if sys.platform != "win32":
                    os.fchmod(file.fileno(), 0o500)
            assert file_hash(program) == executable
        other = inputs[2 if i == 1 else 1]["proof"]["build_inputs_id"]
        observation = inspect_stack(binary, scenario, pin, other, raw, temp)
        assert slot.read_bytes() == raw and file_hash(binary) == executable
        builds.append(dict(revision=i, executable_sha256=executable, source_sha256=digest(raw),
                           build_inputs_id=pin["build_inputs_id"], module_input_id=pin["module_input_id"],
                           **observation))
    for key in ("build_inputs_id", "module_input_id", "executable_sha256", "transcript_sha256"):
        assert len({b[key] for b in builds}) == 3
    assert builds[1]["source_sha256"] == builds[2]["source_sha256"] != builds[0]["source_sha256"]
    # An actual fourth executable using unchanged edited code with a stamp
    # naming the old file must fail before reading the first DAP request.
    wrong = f"v1:{builds[2]['build_inputs_id']}:{builds[0]['source_sha256']}"
    mismatch = cargo(stage, target, wrong)
    result = subprocess.run([mismatch, "dap", scenario, "1"], input=b"", capture_output=True,
                            cwd=temp, timeout=15, env=runtime_env())
    assert result.returncode == 2 and result.stdout == b"" and result.stderr == b"DAP_INPUT_MISMATCH\n"
    return builds, file_hash(mismatch)


def checked_report(report, commit, tree, run, expected, schema):
    assert not report.is_symlink() and report.is_file() and report.stat().st_size <= 65536
    raw = report.read_bytes()
    assert digest(raw) == expected
    record = json.loads(raw)
    assert raw == canonical(record) + b"\n" and record["schema"] == schema
    assert (record["source_commit"], record["source_tree"], record["run"]) == (commit, tree, run)
    assert record["verifier_sha256"] == file_hash(Path(__file__))
    assert record["lock_sha256"] == file_hash(PRODUCT / "Cargo.lock")
    assert record["scenario_sha256"] == file_hash(PRODUCT / "fixtures/expense.json")
    return record


def replay_inputs(record, root):
    # The other host supplies only a pinned receipt. No source text, path,
    # Cargo arguments or executable are accepted from the artifact.
    assert record["scope"] == "installed-core-linux-owned-dap"
    assert record["original_detached"] is True and record["mismatched_module_refused"] is True
    assert all(record[key] is False for key in ("native_session", "database_applied", "release_authority"))
    assert (record["rust"], record["profile"]) == ("1.92.0", "dev")
    peers, original, edited = fixture_sources(root)
    slot = record["retained"]["snapshot_input_id"]
    proposal = record["proposal_content_id"]
    assert all(re.fullmatch("[a-f0-9]{64}", pin) for pin in (slot, proposal))
    inventory = source_set(peers, slot)
    assert canonical(record["retained"]) == canonical(inventory)
    assert len(record["builds"]) == 3
    entries = []
    for i, raw in enumerate((original, edited, edited)):
        row = record["builds"][i]
        _, module, build = module_keys(slot, inventory, proposal, i, raw)
        assert type(row["revision"]) is int and row["revision"] == i
        assert row["source_sha256"] == digest(raw) and row["module_input_id"] == module
        assert row["build_inputs_id"] == build
        proof = dict(build_inputs_id=build, module_input_id=module, saved_sha256=digest(raw),
                     origin="draft" if i else "snapshot")
        entries.append((dict(proof=proof), raw))
    return entries


def verify_replay(direct, replay):
    # Fresh builds on different hosts can emit different ELF or PE files.
    # The complete direct DAP responses (including every refusal) must agree.
    def observations(rows):
        assert len(rows) == 3
        pins = {row["executable_sha256"] for row in rows}
        assert len(pins) == 3 and all(re.fullmatch("[a-f0-9]{64}", pin) for pin in pins)
        return [{k: v for k, v in row.items() if k != "executable_sha256"} for row in rows]

    assert canonical(observations(direct)) == canonical(observations(replay))


def verify_overlap(record):
    expected = dict(stacks=[[90, 49], [94, 49]], disconnected_revision=1, survivor_revision=2,
                    survivor_lines=[94, 93, 94], foreign_source_refusals=3,
                    position_milli=60000, requested_milli=110002, available_milli=107498)
    assert canonical(record["overlap"]) == canonical(expected)
    same = dict(stacks=[[93, 48], [93, 49]], disconnected_revision=2, survivor_revision=0,
                survivor_lines=[93, 92, 93], draft_lines=[93, 94, 93],
                foreign_source_refusals=3, foreign_clear_refusals=2,
                requested_milli=[110000, 110002], available_milli=[107500, 107498])
    assert canonical(record["same_line"]) == canonical(same)
    assert record["client_sha256"] == file_hash(Path(__file__).with_name("expense_dap.py"))
    for key in ("snapshot_recording_sha256", "recording_sha256"):
        assert re.fullmatch("[0-9a-f]{64}", record[key])
    assert record["recording_sha256"] != record["snapshot_recording_sha256"]


def compare_live(temp, builds, modules):
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    try:
        import expense_dap as dap
    finally:
        sys.path.pop(0)
    client = Path(__file__).resolve().with_name("expense_dap.py")
    assert Path(dap.__file__).resolve() == client
    scenario = (PRODUCT / "fixtures/expense.json").resolve()
    programs = [temp / native_filename(f"program-{i}") for i in range(3)]
    hashes = [row["executable_sha256"] for row in builds]
    assert [file_hash(p) for p in programs] == hashes
    baseline, left, right = [execute(p, ["debug-bsl", scenario, "6"], temp) for p in programs]
    assert baseline != left == right and max(len(baseline), len(left)) <= dap.MAX_BYTES
    original, edited, saved = modules
    assert original != edited == saved

    def checked_trace(buffer, raw, decision):
        trace = json.loads(buffer.decode("utf-8"), object_pairs_hook=dap.unique_object)
        assert trace["source"]["sha256"] == digest(raw)
        assert trace["step"] == 6 and trace["decision"] == decision and len(trace["events"]) == 25
        return trace

    snapshot = checked_trace(baseline, original, 93)
    draft = checked_trace(left, edited, 94)
    overlap = dap.overlap(programs[1:], builds[1:], scenario, edited, draft["events"], temp, runtime_env())
    same = dap.same_line(programs[::2], builds[::2], scenario, (original, saved),
                         (snapshot, draft), temp, runtime_env())
    assert [file_hash(p) for p in programs] == hashes
    result = dict(client_sha256=file_hash(client), recording_sha256=digest(left), overlap=overlap,
                  snapshot_recording_sha256=digest(baseline), same_line=same)
    verify_overlap(result)
    return result


def retained_builds(folder, report, commit, tree, run, expected):
    # The two commands share only a same-job, non-exported directory. The
    # digest comes from the step which checked the complete direct DAP trace.
    folder_stat = folder.lstat()
    assert stat.S_ISDIR(folder_stat.st_mode) and stat.S_IMODE(folder_stat.st_mode) == 0o700
    assert folder_stat.st_uid == os.getuid()
    record = checked_report(report, commit, tree, run, expected, "rentgen.expense.saved-replay/3")
    verify_overlap(record)
    assert record["scope"] == "replayed-saves-linux-owned-dap"
    assert record["direct_sha256"] == os.environ["RENTGEN_DIRECT_REPORT_SHA256"]
    baseline, first, second = record["builds"]
    assert baseline["source_sha256"] == file_hash(MODULE) != first["source_sha256"] == second["source_sha256"]
    for key in ("build_inputs_id", "executable_sha256"):
        assert len({row[key] for row in record["builds"]}) == 3
    for number, row in enumerate(record["builds"]):
        assert type(row["revision"]) is int and row["revision"] == number
        program = folder / f"program-{number}"
        info = program.lstat()
        assert stat.S_ISREG(info.st_mode) and stat.S_IMODE(info.st_mode) == 0o500
        assert info.st_nlink == 1 and info.st_uid == os.getuid() and 0 < info.st_size <= 64 * 1024**2
        assert file_hash(program) == row["executable_sha256"]
    return [baseline, first, second]


def compare_editor(folder, commit, tree):
    report = Path("output/saved-replay.json")
    run = f"{os.environ['GITHUB_RUN_ID']}/{os.environ['GITHUB_RUN_ATTEMPT']}"
    args = (folder, report, commit, tree, run, os.environ["RENTGEN_SAVED_REPORT_SHA256"])
    records = retained_builds(*args)
    print("SAVED_WINDOW_INPUTS_MATCH", flush=True)
    sys.path.insert(0, str(Path(__file__).resolve().parent / "editor_workbench"))
    try:
        import expense_window
    finally:
        sys.path.pop(0)
    try:
        expense_window.main(saved=(folder, records))
    except expense_window.Rejected as error:
        print("SAVED_WINDOW_" + str(error), flush=True)
        raise SystemExit(1) from None
    except Exception as error:
        print(f"SAVED_WINDOW_FAILED {type(error).__name__} {expense_window.failure_site(error)}", flush=True)
        raise SystemExit(1) from None
    assert retained_builds(*args) == records
    print("SAVED_WINDOW_OUTPUTS_MATCH", flush=True)


def checkout(stage, commit):
    stage.mkdir(mode=0o700)
    files = [PRODUCT / "Cargo.lock", PRODUCT / "Cargo.toml", PRODUCT / "src", PRODUCT / "fixtures",
             MODULE, Path("LICENSE"), PRODUCT / "examples/notices.rs"]
    raw = subprocess.check_output(["git", "archive", commit, "--", *(p.as_posix() for p in files)])
    subprocess.run(["tar", "-xf", "-"], cwd=stage, input=raw, check=True)
    assert (stage / MODULE).read_bytes() == MODULE.read_bytes()


def replay_in(temp, commit, tree):
    if not __debug__:
        raise RuntimeError("The saved build check needs enabled assertions")
    assert sys.platform in {"linux", "win32"} and STAMP not in os.environ
    run = f"{os.environ['GITHUB_RUN_ID']}/{os.environ['GITHUB_RUN_ATTEMPT']}"
    expected = os.environ["RENTGEN_DIRECT_REPORT_SHA256"]
    direct = checked_report(Path("output/direct/saved-expense.json"), commit, tree, run, expected,
                            "rentgen.expense.saved-build/1")
    entries = replay_inputs(direct, Path.cwd())
    stage = temp / "builder"
    checkout(stage, commit)
    (temp / "project").mkdir(mode=0o700)
    for i, (_, raw) in enumerate(entries):
        (temp / f"project/saved-{i}.bsl").write_bytes(raw)
    builds, mismatch = observe(stage, temp, [row for row, _ in entries], editor=True)
    verify_replay(direct["builds"], builds)
    live = compare_live(temp, builds, [raw for _, raw in entries])
    platform = "windows" if sys.platform == "win32" else "linux"
    return dict(schema="rentgen.expense.saved-replay/3", scope=f"replayed-saves-{platform}-owned-dap",
                **live,
                source_commit=commit, source_tree=tree, run=run, direct_sha256=expected,
                verifier_sha256=file_hash(Path(__file__)), lock_sha256=file_hash(PRODUCT / "Cargo.lock"),
                scenario_sha256=file_hash(PRODUCT / "fixtures/expense.json"), rust="1.92.0", profile="dev",
                builds=builds, invalid_executable_sha256=mismatch, mismatched_module_refused=True,
                native_session=False, database_applied=False, release_authority=False)


def replay_builds(folder, commit, tree):
    with TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="saved-expense-") as dest:
        temp = Path(dest)
        result = replay_in(temp, commit, tree)
        folder.mkdir(mode=0o700)
        for name in ("program-0", "program-1", "program-2"):
            (temp / name).rename(folder / name)
    print(canonical(result).decode())


def main():
    if not __debug__:
        raise RuntimeError("The saved build check needs enabled assertions")
    assert sys.platform == "linux" and os.uname().machine == "x86_64"
    assert sys.version_info[:3] == (3, 11, 15) and os.getuid() and STAMP not in os.environ
    assert sys.argv[1:] in ([], ["--replay"], ["--compare-editor"])
    root = Path.cwd()
    commit = os.environ["GITHUB_SHA"]
    tree = subprocess.check_output(["git", "rev-parse", "HEAD^{tree}"]).decode().strip()
    assert subprocess.check_output(["git", "rev-parse", "HEAD"]).decode().strip() == commit
    assert os.environ["GITHUB_REF"] == "refs/heads/main" and os.environ["GITHUB_EVENT_NAME"] == "push"
    folder = Path(os.environ["RUNNER_TEMP"]) / "expense-saves"
    if sys.argv[1:] == ["--replay"]:
        return replay_builds(folder, commit, tree)
    if sys.argv[1:] == ["--compare-editor"]:
        return compare_editor(folder, commit, tree)
    scanner, library, helper = [Path(os.environ[key]) for key in
                                ("RENTGEN_TEST_LINUX_SCANNER", "RENTGEN_SEMANTIC_MODULE", "RENTGEN_PAIRED_SOURCES")]
    wheel, = (root / "dist").glob("rentgen_core-*-py3-none-any.whl")
    prior = Path("output/installed-linux-capture")
    installed = json.loads((prior / "acceptance.json").read_bytes())
    preview = json.loads((prior / "preview-pairs.json").read_bytes())
    queries = json.loads(Path("output/installed-source-queries.json").read_bytes())
    assert installed["source_commit"] == queries["source_commit"] == preview["source_commit"] == commit
    assert installed["source_tree"] == queries["source_tree"] == tree
    assert installed["wheel"]["sha256"] == queries["wheel_sha256"] == preview["wheel_sha256"] == file_hash(wheel)
    assert installed["scanner"]["sha256"] == file_hash(scanner) == os.environ["RENTGEN_TEST_LINUX_SCANNER_SHA256"]
    assert queries["module_sha256"] == file_hash(library) and preview["helper_sha256"] == file_hash(helper)
    pins = [file_hash(p) for p in (wheel, scanner, library, helper)]
    with TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="saved-expense-") as dest:
        temp = Path(dest)
        stage = temp / "builder"
        checkout(stage, commit)
        inputs = from_core(temp, wheel, scanner, library, helper)
        builds, mismatch = observe(stage, temp, inputs)
        assert pins == [file_hash(p) for p in (wheel, scanner, library, helper)]
    selected = inputs[1]["selection"]
    result = dict(schema="rentgen.expense.saved-build/1", scope="installed-core-linux-owned-dap",
                  source_commit=commit, source_tree=tree,
                  run=f"{os.environ['GITHUB_RUN_ID']}/{os.environ['GITHUB_RUN_ATTEMPT']}",
                  wheel_sha256=pins[0], scanner_sha256=pins[1], semantic_sha256=pins[2], helper_sha256=pins[3],
                  verifier_sha256=file_hash(Path(__file__)), lock_sha256=file_hash(PRODUCT / "Cargo.lock"),
                  scenario_sha256=file_hash(PRODUCT / "fixtures/expense.json"), rust="1.92.0", profile="dev",
                  retained=selected["source_set"], proposal_content_id=selected["proposal_content_id"],
                  builds=builds, invalid_executable_sha256=mismatch, mismatched_module_refused=True,
                  original_detached=True, native_session=False, database_applied=False, release_authority=False)
    print(canonical(result).decode())


if __name__ == "__main__":
    main()
