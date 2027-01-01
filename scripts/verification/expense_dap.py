"""Drive rentgen-expense dap over stdio and compare every stop with debug-bsl."""

from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from threading import Event, Timer


MODULE = Path("integrations/expense-bsl/ExpenseDemo/Forms/Check/Ext/Form/Module.bsl")
SOURCE = {"name": "Module.bsl", "path": "/Module.bsl", "sourceReference": 1}
LINES = (89, 92, 93)
MAX_BODY = 64 * 1024
MAX_BYTES = 1024 * 1024
TIMEOUT = 20


@contextmanager
def pipe():
    reader, writer = os.pipe()
    with os.fdopen(reader, "rb") as incoming, os.fdopen(writer, "wb") as outgoing:
        yield incoming, outgoing


@contextmanager
def child(argv, error=b"", *, cwd=None, env=None, timeout=TIMEOUT):
    # Keep both readers outside Popen so even communicate() cannot buffer
    # unlimited output. The watchdog also covers blocked reads and writes.
    with pipe() as (out, stdout), pipe() as (err, stderr), subprocess.Popen(
        argv, stdin=subprocess.PIPE, stdout=stdout, stderr=stderr, cwd=cwd, env=env
    ) as process:
        stdout.close()
        stderr.close()
        expired = Event()

        def stop_process():
            expired.set()
            process.kill()

        timer = Timer(timeout, stop_process)
        timer.start()
        try:
            yield process, out
            # A disconnect must close the adapter even with stdin still open.
            assert out.read(1) == b"", "unexpected trailing stdout"
            assert err.read(128) == error, "unexpected stderr"
            assert process.wait(timeout=5) == (2 if error else 0), "unexpected exit status"
        finally:
            timer.cancel()
            timer.join()
            if process.poll() is None:
                process.kill()
            if expired.is_set():
                raise TimeoutError(f"{argv[1]} exceeded {timeout}s") from None


def unique_object(pairs):
    result = dict(pairs)
    assert len(result) == len(pairs), "duplicate JSON field"
    return result


def frame(payload):
    assert 0 < len(payload) <= MAX_BODY
    return b"Content-Length: %d\r\n\r\n" % len(payload) + payload


def integer(message, key):
    assert type(message[key]) is int, key
    return message[key]


class Client:
    def __init__(self, process, out, *, source_sha256):
        self.stdin = process.stdin
        self.stdout = out
        self.source = dict(SOURCE, checksums=[{"algorithm": "SHA256", "checksum": source_sha256}])
        self.sent = self.received = 0
        self.remaining = MAX_BYTES
        self.frames = set()
        self.references = set()
        self.breakpoints = {}
        self.previous = None

    def send(self, command, **arguments):
        self.sent += 1
        request = dict(seq=self.sent, type="request", command=command, arguments=arguments)
        self.stdin.write(frame(json.dumps(request, ensure_ascii=False).encode("utf-8")))
        self.stdin.flush()
        return self.sent

    def receive(self):
        header = re.fullmatch(rb"Content-Length: ([1-9][0-9]{0,6})\r\n", self.stdout.readline(64))
        assert header and self.stdout.read(2) == b"\r\n", "invalid DAP header"
        size = int(header[1])
        assert size <= min(MAX_BODY, self.remaining), "DAP output exceeds frame or session limit"
        self.remaining -= size
        payload = self.stdout.read(size)
        assert len(payload) == size, "truncated DAP body"
        message = json.loads(payload.decode("utf-8"), object_pairs_hook=unique_object)
        self.received += 1
        assert integer(message, "seq") == self.received, "adapter sequence"
        return message

    def response(self, command, seq, error=None):
        reply = self.receive()
        assert reply["type"] == "response" and reply["command"] == command, command
        assert integer(reply, "request_seq") == seq, command
        assert reply["success"] is (error is None), command
        if error:
            assert reply["message"] == error, (command, error)
        return reply.get("body")

    def call(self, command, *, error=None, **arguments):
        return self.response(command, self.send(command, **arguments), error)

    def event(self, name):
        event = self.receive()
        assert event["type"] == "event" and event["event"] == name, name
        return event.get("body")

    def check_source(self, actual):
        # The path is a fixed virtual label even on Windows. Never normalize it.
        assert integer(actual, "sourceReference") == 1 and actual == self.source, "unexpected DAP source"

    def check_module(self, module):
        sources = self.call("loadedSources")["sources"]
        assert len(sources) == 1
        self.check_source(sources[0])
        virtual = self.call("source", sourceReference=1)
        assert virtual["content"].encode("utf-8") == module
        assert virtual["mimeType"] == "text/x-rentgen-expense-bsl"
        assert self.call("source", sourceReference=1, source=sources[0]) == virtual
        locations = self.call("breakpointLocations", source=sources[0], line=89, endLine=93)
        assert [integer(item, "line") for item in locations["breakpoints"]] == [89, 91, 92, 93]

    def launch(self, stop_on_entry, *, wait_for_model=False, **pins):
        capabilities = self.call("initialize", adapterID="rentgen-expense",
                                 linesStartAt1=True, columnsStartAt1=True, pathFormat="path")
        assert capabilities["supportsConfigurationDoneRequest"] is True
        assert capabilities["supportsStepBack"] is True
        assert capabilities["supportsConditionalBreakpoints"] is True
        if pins:
            self.call("launch", program="other.bsl", error="DAP_UNSUPPORTED")
            for key in pins:
                self.call("launch", error="DAP_INPUT_MISMATCH", **{**pins, key: "0" * 64})
        options = dict(rentgenWaitForModel=True) if wait_for_model else {}
        launch = self.send("launch", stopOnEntry=stop_on_entry, **pins, **options)
        self.event("initialized")
        if wait_for_model:
            # A premature source response must not release the first frame.
            self.call("source", sourceReference=1)
        if not stop_on_entry:
            points = [{"line": line} for line in LINES]
            points.extend([{"line": 1}, {"line": 82, "condition": "Истина"}])
            result = self.call("setBreakpoints", source=self.source, breakpoints=points)["breakpoints"]
            assert len(result) == len(points)
            for index, point in enumerate(result):
                assert point["verified"] is (index < len(LINES))
                if point["verified"] or "source" in point:
                    self.check_source(point["source"])
                if point["verified"]:
                    assert integer(point, "line") == points[index]["line"]
                    self.breakpoints[point["line"]] = integer(point, "id")
            assert len(set(self.breakpoints.values())) == len(LINES)
            for path in ("Module.bsl", "//Module.bsl", "/module.bsl", "other.bsl", "module.bsl", "dir/Module.bsl", r"dir\Module.bsl"):
                foreign = dict(self.source, path=path)
                for command, args in (("setBreakpoints", {"breakpoints": []}),
                                      ("breakpointLocations", {"line": 89}),
                                      ("source", {"sourceReference": 1})):
                    assert self.call(command, source=foreign, error="DAP_STALE_REFERENCE", **args) is None
        self.call("configurationDone")
        self.response("launch", launch)

    def prepare_entry(self, module, source_sha256):
        ready = "rentgenModelReady"
        self.call(ready, sourceSha256=source_sha256, error="DAP_INVALID_STATE")
        self.call("stackTrace", threadId=1, error="DAP_NOT_STOPPED")
        virtual = self.call("source", sourceReference=1, source=dict(path="/Module.bsl", sourceReference=1))
        assert virtual["content"].encode("utf-8") == module
        assert virtual["mimeType"] == "text/x-rentgen-expense-bsl"
        self.call(ready, sourceSha256="0" * 64, error="DAP_INPUT_MISMATCH")
        self.call("stackTrace", threadId=1, error="DAP_NOT_STOPPED")
        # The next message after the acknowledgement must be the entry event.
        assert self.call(ready, sourceSha256=source_sha256) == {}

    def stop(self, expected, reason, command=None):
        if command:
            self.call(command, threadId=1)
        stopped = self.event("stopped")
        assert stopped["reason"] == reason and integer(stopped, "threadId") == 1, (command, expected["line"])
        assert stopped["allThreadsStopped"] is True
        if reason == "breakpoint":
            assert stopped["hitBreakpointIds"] == [self.breakpoints[expected["line"]]]
        else:
            assert "hitBreakpointIds" not in stopped
        if self.previous is None:
            threads = self.call("threads")["threads"]
            assert len(threads) == 1 and integer(threads[0], "id") == 1
        frames = self.call("stackTrace", threadId=1)["stackFrames"]
        assert len(frames) == 2
        for actual, recorded in zip(frames, expected["stack"], strict=True):
            assert actual["name"] == recorded["function"] and integer(actual, "line") == recorded["line"]
            assert integer(actual, "column") == 1
            self.check_source(actual["source"])
            assert integer(actual, "id") not in self.frames
            self.frames.add(actual["id"])
        top, caller = (item["id"] for item in frames)
        assert self.call("scopes", frameId=caller)["scopes"] == []
        scopes = self.call("scopes", frameId=top)["scopes"]
        assert len(scopes) == 1
        ref = integer(scopes[0], "variablesReference")
        assert ref > 0 and ref not in self.references
        self.references.add(ref)
        if self.previous:
            old_top, old_caller, old_ref = self.previous
            for old in (old_top, old_caller):
                self.call("scopes", frameId=old, error="DAP_STALE_REFERENCE")
            self.call("variables", variablesReference=old_ref, error="DAP_STALE_REFERENCE")
        values = self.call("variables", variablesReference=ref)["variables"]
        assert all(integer(item, "variablesReference") == 0 for item in values)
        actual = {item["name"]: item["value"] for item in values}
        assert len(actual) == len(values) and actual == {
            key: json.dumps(value, ensure_ascii=False) for key, value in expected["locals"].items()
        }, (command, expected["line"])
        if self.previous is None:
            page = self.call("variables", variablesReference=ref, start=1, count=2)
            assert len(values) > 3 and page["variables"] == values[1:3]
        self.previous = top, caller, ref

    def check_read_only(self):
        top, _, ref = self.previous
        before = self.call("variables", variablesReference=ref)
        for context in ("hover", "watch"):
            lookup = self.call("evaluate", frameId=top, expression="Позиция.sku", context=context)
            assert lookup["result"] == '"SWITCH"' and integer(lookup, "variablesReference") == 0
        code = 'Выполнить("Сумма = 1;")'
        self.call("evaluate", frameId=top, expression=code, context="watch", error="DAP_UNKNOWN_VARIABLE")
        self.call("evaluate", frameId=top, expression=code, context="repl", error="DAP_UNSUPPORTED")
        self.call("setVariable", variablesReference=ref, name="Сумма", value="1", error="DAP_UNSUPPORTED")
        assert self.call("variables", variablesReference=ref) == before

    def finish(self):
        assert self.call("continue", threadId=1)["allThreadsContinued"] is True
        self.event("terminated")
        assert self.call("threads")["threads"] == []
        self.call("disconnect")


def recording(argv, module):
    with child(argv) as (_, out):
        raw = out.read(MAX_BYTES + 1)
        assert len(raw) <= MAX_BYTES and raw.endswith(b"\n")
    report = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_object)
    assert report["step"] == 6 and report["decision"] == 93
    assert module.startswith(b"\xef\xbb\xbf") and report["source"]["sha256"] == hashlib.sha256(module).hexdigest()
    events = report["events"]
    # The two CABLE rows share the accumulator. Only the first initializes it.
    assert [integer(event, "line") for event in events] == [
        67, 71, 72, 74, 78, 80, 81,
        82, 85, 86, 87, 89,
        82, 85, 86, 87, 89,
        82, 85, 86, 89,
        91, 92, 92, 93,
    ]
    for event in events:
        assert event["stack"] == [
            {"function": "ПрименитьКоманду", "line": event["line"]},
            {"function": "РассчитатьШаги", "line": 48},
        ]
    hits = [event for event in events if event["line"] in LINES]
    assert [event["line"] for event in hits] == [89, 89, 89, 92, 92, 93]
    inserts = [event["locals"] for event in hits[:3]]
    assert [(v["Позиция.sku"], v["Позиция.milli"], v["Сумма"]) for v in inserts] == [
        ("SWITCH", 2000, 0), ("CABLE", 60000, 0), ("CABLE", 50000, 60000)
    ]
    assert [event["locals"]["Пара.Ключ"] for event in hits[3:5]] == ["SWITCH", "CABLE"]
    last = events[-1]["locals"]
    assert last["Пара.Ключ"] == "CABLE" and last["Пара.Значение"] == 110000
    assert last["Остатки[Пара.Ключ]"] == 107500 and last["Движения.Количество()"] == 0
    return hashlib.sha256(raw).hexdigest(), events, hits


def conditional_trace(argv, events, pins):
    with child(argv) as streams:
        client = Client(*streams, source_sha256=pins["sourceSha256"])
        client.launch(True, **pins)
        client.stop(events[0], "entry")
        points = [
            {"line": 92, "condition": "Пара.Значение > Остатки[Пара.Ключ]"},
            {"line": 89, "condition": 'Позиция.sku = "CABLE"'},
            {"line": 85, "condition": "Сумма = 0"},
            {"line": 86, "condition": "Сумма > 0"},
            {"line": 93, "condition": "Пара.Ключ = 110000"},
            {"line": 91, "condition": "Вычислить(1) = 1"},
        ]
        result = client.call("setBreakpoints", source=client.source, breakpoints=points)["breakpoints"]
        assert len(result) == len(points)
        for index, point in enumerate(result):
            assert point["verified"] is (index < 2)
            if point["verified"]:
                client.check_source(point["source"])
                line = integer(point, "line")
                assert line == points[index]["line"] == integer(point, "id")
                client.breakpoints[line] = line
        # Check both the variables and the handles at each visit, including
        # the non-matching SWITCH record reached by stepping explicitly.
        trace = []
        for command, index, reason in (
            ("continue", 16, "breakpoint"), ("continue", 20, "breakpoint"),
            ("continue", 23, "breakpoint"), ("stepBack", 22, "step"),
            ("next", 23, "breakpoint"), ("next", 24, "step"),
            ("reverseContinue", 23, "breakpoint"), ("reverseContinue", 20, "breakpoint"),
        ):
            client.stop(events[index], reason, command)
            trace.append(index)
        assert client.call("setBreakpoints", source=client.source, breakpoints=[])["breakpoints"] == []
        client.finish()
    return dict(lines=sorted(client.breakpoints), event_indexes=trace, refused=len(points) - 2)


def exercise(argv, module, events, hits, pins):
    with child(argv) as streams:
        client = Client(*streams, source_sha256=pins["sourceSha256"])
        client.launch(False)
        client.stop(hits[0], "breakpoint")
        client.check_module(module)
        client.check_read_only()
        for hit in hits[1:]:
            client.stop(hit, "breakpoint", "continue")
        client.stop(hits[4], "breakpoint", "stepBack")
        client.stop(hits[3], "breakpoint", "reverseContinue")
        client.stop(hits[2], "breakpoint", "reverseContinue")
        client.stop(hits[3], "breakpoint", "continue")
        client.stop(hits[4], "breakpoint", "next")
        client.stop(hits[5], "breakpoint", "continue")
        client.finish()

    with child(argv) as streams:
        client = Client(*streams, source_sha256=pins["sourceSha256"])
        client.launch(True, **pins)
        client.stop(events[0], "entry")
        client.check_module(module)
        for event in events[1:]:
            client.stop(event, "step", "next")
        client.stop(events[-2], "step", "stepBack")
        client.stop(events[0], "entry", "reverseContinue")
        client.finish()

    with child(argv) as streams:
        client = Client(*streams, source_sha256=pins["sourceSha256"])
        client.launch(True, wait_for_model=True, **pins)
        client.prepare_entry(module, pins["sourceSha256"])
        client.stop(events[0], "entry")
        client.call("rentgenModelReady", sourceSha256=pins["sourceSha256"], error="DAP_INVALID_STATE")
        client.stop(events[1], "step", "next")
        client.finish()

    duplicate = (b'{"type":"request","seq":1,"seq":1,"command":"initialize",'
                 b'"arguments":{"adapterID":"rentgen-expense"}}')
    for packet, error in (
        (b"Content-Length: -1\r\n\r\n", b"DAP_INVALID_FRAME\n"),
        (frame(duplicate), b"DAP_INVALID_REQUEST\n"),
    ):
        with child(argv, error) as (process, _):
            process.communicate(packet, timeout=5)


def start_saved(streams, build, scenario_sha256, events, index, point):
    client = Client(*streams, source_sha256=build["source_sha256"])
    client.source["adapterData"] = dict(buildInputsId=build["build_inputs_id"])
    client.call("initialize", adapterID="rentgen-expense")
    launch = client.send("launch", stopOnEntry=True, sourceSha256=build["source_sha256"],
                         scenarioSha256=scenario_sha256, buildInputsId=build["build_inputs_id"])
    client.event("initialized")
    assert client.event("loadedSource") == dict(reason="new", source=client.source)
    line = point["line"]
    result = client.call("setBreakpoints", source=client.source, breakpoints=[point])
    assert result["breakpoints"] == [dict(verified=True, id=line, line=line, source=client.source)]
    client.breakpoints[line] = line
    client.call("configurationDone")
    client.response("launch", launch)
    client.stop(events[0], "entry")
    client.stop(events[index], "breakpoint", "continue")
    return client


def live_stack(client, other, module):
    # Frame and variable handles are local to one adapter. Only a source
    # carries a build identity, including when the two texts are identical.
    assert client.call("source", sourceReference=1, source=other.source, error="DAP_STALE_REFERENCE") is None
    assert client.call("source", sourceReference=1, source=client.source)["content"].encode("utf-8") == module
    frames = client.call("stackTrace", threadId=1)["stackFrames"]
    top, caller, ref = client.previous
    assert [integer(frame, "id") for frame in frames] == [top, caller]
    for frame in frames:
        client.check_source(frame["source"])
    scope, = client.call("scopes", frameId=top)["scopes"]
    assert integer(scope, "variablesReference") == ref
    values = client.call("variables", variablesReference=ref)["variables"]
    return frames, values


def overlap(programs, saved, scenario, raw, events, cwd, env):
    first, second = programs
    one, two = saved
    assert one["build_inputs_id"] != two["build_inputs_id"]
    assert one["source_sha256"] == two["source_sha256"] == hashlib.sha256(raw).hexdigest()
    pin = digest(scenario)
    with child([second, "dap", scenario, "6"], cwd=cwd, env=env) as outer:
        survivor = start_saved(outer, two, pin, events, 24, dict(line=94))
        with child([first, "dap", scenario, "6"], cwd=cwd, env=env) as inner:
            assert outer[0].pid != inner[0].pid
            earlier = start_saved(inner, one, pin, events, 16, dict(line=90, condition='Позиция.sku = "CABLE"'))
            a = live_stack(earlier, survivor, raw)
            b = live_stack(survivor, earlier, raw)
            assert outer[0].poll() is inner[0].poll() is None
            earlier.call("disconnect")
        # The inner pipe reached EOF and its process exited successfully.
        assert live_stack(survivor, earlier, raw) == b
        survivor.stop(events[23], "step", "stepBack")
        survivor.stop(events[24], "breakpoint", "next")
        survivor.call("disconnect")
    stacks = [[integer(frame, "line") for frame in frames] for frames, _ in (a, b)]
    return dict(stacks=stacks, disconnected_revision=one["revision"], survivor_revision=two["revision"],
                survivor_lines=[events[i]["line"] for i in (24, 23, 24)], foreign_source_refusals=3,
                position_milli=events[16]["locals"]["Позиция.milli"],
                requested_milli=events[24]["locals"]["Пара.Значение"],
                available_milli=events[24]["locals"]["Остатки[Пара.Ключ]"])


def same_line(programs, builds, scenario, modules, traces, cwd, env):
    # In the snapshot line 93 returns a refusal. In the saved draft it
    # tests availability. Both channels deliberately expose /Module.bsl:93.
    snapshot, draft = builds
    original, edited = modules
    assert snapshot["build_inputs_id"] != draft["build_inputs_id"]
    assert snapshot["source_sha256"] != draft["source_sha256"]
    assert [hashlib.sha256(raw).hexdigest() for raw in modules] == [b["source_sha256"] for b in builds]
    base, changed = [trace["events"] for trace in traces]
    assert base[24]["line"] == changed[23]["line"] == 93
    pin = digest(scenario)
    with child([programs[0], "dap", scenario, "6"], cwd=cwd, env=env) as outer:
        first = start_saved(outer, snapshot, pin, base, 24, dict(line=93))
        with child([programs[1], "dap", scenario, "6"], cwd=cwd, env=env) as inner:
            assert outer[0].pid != inner[0].pid
            point = dict(line=93, condition="Пара.Значение > Остатки[Пара.Ключ]")
            second = start_saved(inner, draft, pin, changed, 23, point)
            # Clearing points for the other source must leave the local
            # breakpoint installed, even with the same line and reference.
            for client, other in ((first, second), (second, first)):
                assert client.call("setBreakpoints", source=other.source, breakpoints=[],
                                   error="DAP_STALE_REFERENCE") is None
            a = live_stack(first, second, original)
            b = live_stack(second, first, edited)
            assert outer[0].poll() is inner[0].poll() is None
            second.stop(changed[24], "step", "next")
            second.stop(changed[23], "breakpoint", "stepBack")
            second.call("disconnect")
        assert live_stack(first, second, original) == a
        first.stop(base[23], "step", "stepBack")
        first.stop(base[24], "breakpoint", "next")
        first.call("disconnect")
    stacks = [[integer(frame, "line") for frame in frames] for frames, _ in (a, b)]
    locals_at_stop = [{row["name"]: json.loads(row["value"]) for row in rows} for _, rows in (a, b)]
    return dict(stacks=stacks, disconnected_revision=draft["revision"], survivor_revision=snapshot["revision"],
                survivor_lines=[base[i]["line"] for i in (24, 23, 24)],
                draft_lines=[changed[i]["line"] for i in (23, 24, 23)],
                foreign_source_refusals=3, foreign_clear_refusals=2,
                requested_milli=[row["Пара.Значение"] for row in locals_at_stop],
                available_milli=[row["Остатки[Пара.Ключ]"] for row in locals_at_stop])


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def main(exe, scenario, step, output):
    if not __debug__:
        raise RuntimeError("Assertions are required")
    assert step == "6"
    exe = Path(exe).resolve(strict=True)
    module = MODULE.read_bytes()
    pin, events, hits = recording([exe, "debug-bsl", scenario, step], module)
    pins = dict(sourceSha256=hashlib.sha256(module).hexdigest(), scenarioSha256=digest(Path(scenario)))
    argv = [exe, "dap", scenario, step]
    exercise(argv, module, events, hits, pins)
    conditional = conditional_trace(argv, events, pins)
    receipt = dict(
        schema=1, scope="expense-dap", source=os.environ["GITHUB_SHA"], run=os.environ["GITHUB_RUN_ID"],
        attempt=os.environ["GITHUB_RUN_ATTEMPT"], platform=sys.platform, native_session=False,
        cli=digest(exe), scenario=pins["scenarioSha256"], module=pins["sourceSha256"],
        conditional=conditional, recording=pin, step=6, events=len(events), breakpoint_lines=[event["line"] for event in hits],
        checks=["source_bytes", "input_pins", "program_and_path_refused", "stack", "locals", "paging",
                "stale_references", "hover", "watch", "read_only", "breakpoints", "stopOnEntry",
                "next", "stepBack", "reverseContinue", "source_before_entry", "one_ready_ack",
                "conditional_breakpoints", "conditional_reverse", "conditional_clear",
                "terminated", "disconnect", "invalid_frame", "duplicate_field"],
    )
    with Path(output).open("x", encoding="utf-8", newline="\n") as stream:
        json.dump(receipt, stream, separators=(",", ":"))
        stream.write("\n")


if __name__ == "__main__":
    main(*sys.argv[1:])
