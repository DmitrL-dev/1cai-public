"""Test-only access to the installed Core Windows Job owner and official MCP SDK."""

import ctypes
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryFile
import time


def failure_label(raw, error):
    """Return a fixed diagnostic code. Never forward child streams or paths."""
    for label in (b"Access", b"Busy", b"Storage", b"InvalidSource", b"InvalidForm",
                  b"InvalidQuery", b"Limit", b"Cancelled", b"Corrupt"):
        if error.strip() == b"rentgen-semantic: " + label:
            return "baseline_" + label.decode("ascii")
    try:
        code = json.loads(raw)["error"]["code"]
    except (ValueError, KeyError, TypeError):
        return "child_failed"
    if code in ("SEMANTIC_MODULE_UNAVAILABLE", "SEMANTIC_CACHE_UNAVAILABLE", "SEMANTIC_BUSY",
                "SEMANTIC_INVALID_SOURCE", "SEMANTIC_LIMIT_EXCEEDED", "SOURCE_REF_MISMATCH",
                "SOURCE_NOT_FOUND", "SNAPSHOT_CORRUPT", "PROJECT_FORBIDDEN", "INVALID_ARGUMENT",
                "INVALID_QUERY_OPTIONS", "OPERATION_INTERRUPTED"):
        return code
    return "cli_refused"


def wait_drained(job, *, clock=time.monotonic, delay=time.sleep):
    # Exit of the root process and the final Job accounting update need not
    # be simultaneous. Never take a measurement from an undrained tree.
    deadline = clock() + 5
    while job.active():
        if clock() >= deadline:
            return False
        delay(0.01)
    return True


def measure(args):
    from rentgen_core.native_process import OwnedProcess, _Accounting, _Extended, _api

    exe = Path(args[0])
    if not exe.is_absolute() or exe.name.lower() not in {"rentgen-semantic.exe", "python.exe"}:
        raise ValueError("Expected a trusted absolute benchmark executable")
    line = subprocess.list2cmdline(args)
    with TemporaryFile() as out, TemporaryFile() as err:
        start = time.perf_counter_ns()
        with OwnedProcess(line, exe, out, err, cwd=Path.cwd()) as child:
            code = child.wait(timeout=180)
            if not wait_drained(child.job):
                return {"refused": "active_descendants"}
            elapsed = (time.perf_counter_ns() - start) // 1000
            memory, accounting = _Extended(), _Accounting()
            for field, data in [(9, memory), (1, accounting)]:
                if not _api().QueryInformationJobObject(child.job.handle, field, ctypes.byref(data),
                                                        ctypes.sizeof(data), None):
                    raise ctypes.WinError()
            if accounting.active:
                return {"refused": "active_job"}
        out.seek(0)
        raw = out.read(2 * 1024**2 + 2)
        if code:
            err.seek(0)
            return dict(refused=failure_label(raw, err.read(256)), exit=code, processes=accounting.total)
        if not memory.peak_job:
            return {"refused": "missing_peak_job_bytes", "processes": accounting.total}
        if len(raw) > 2 * 1024**2 + 1:
            return {"refused": "oversize"}
    return dict(elapsed_us=elapsed, peak_job_bytes=memory.peak_job, processes=accounting.total,
                payload=json.loads(raw))


def count_session_calls(run, args, session_type):
    """Count calls in a separate invocation. Leave measured Jobs uninstrumented."""
    from contextlib import redirect_stdout
    import io

    targets = {getattr(session_type, name).__code__: name for name in ("__enter__", "read_source", "__exit__")}
    counts = dict.fromkeys(targets.values(), 0)

    def observe(frame, event, _arg):
        if event == "call" and frame.f_code in targets:
            counts[targets[frame.f_code]] += 1

    previous = sys.getprofile()
    captured = io.StringIO()
    try:
        with redirect_stdout(captured):
            sys.setprofile(observe)
            code = run(args)
    finally:
        sys.setprofile(previous)
    if code or captured.tell() > 2 * 1024**2 + 1:
        raise RuntimeError("Counted call refused")
    return dict(counts=counts, result=json.loads(captured.getvalue())["result"])


async def sdk(args, *, batch=False, metadata=False, text=False, unlinked=False, identity=False, module_source=False, verify_inputs=False,
              entrypoint=("-m", "rentgen_core.stdio_mcp")):
    from mcp import ClientSession, StdioServerParameters
    from mcp.client.stdio import stdio_client

    tool = "rentgen_module_source" if module_source else "rentgen_source_batch" if batch else "rentgen_semantic_query"
    project, snapshot, target, *options = args
    server = StdioServerParameters(command=sys.executable, args=[
        "-I", "-B", "-X", "utf8", *entrypoint,
        "--project", project, "--allow-tool", tool, *options])
    async with stdio_client(server) as (read, write), ClientSession(read, write) as session:
        await session.initialize()
        tools = (await session.list_tools()).tools
        if [t.name for t in tools] != [tool] or tools[0].annotations.readOnlyHint is not True:
            raise RuntimeError("Scoped SDK inventory differs")
        query = dict(project_id=project, snapshot_id=snapshot)
        if module_source:
            query.update(path=target)
            if verify_inputs:
                query.update(verify_inputs=True)
        elif batch:
            query.update(refs=json.loads(target))
        elif identity:
            query.update(query="inputs" if verify_inputs else "identity", path=target)
        elif metadata:
            query.update(query="metadata", name=target)
        elif text:
            query.update(query="text", name=target)
        elif unlinked:
            query.update(query="unlinked")
        else:
            query.update(query="references", path=target, name="Probe")
        for change, code in [({"project_id": "00000000-0000-4000-8000-000000000000"}, "MCP_PROJECT_FORBIDDEN"),
                             ({"cache": "forbidden"}, "INVALID_ARGUMENT")]:
            denied = await session.call_tool(tool, query | change)
            if not denied.isError or denied.structuredContent["error"]["code"] != code:
                raise RuntimeError("Expected a protected MCP refusal")
        result = await session.call_tool(tool, query)
        if (result.isError or json.loads(result.content[0].text) != result.structuredContent
                or result.meta and "rentgenOutputScope" in result.meta):
            raise RuntimeError("Installed SDK representations differ")
        key = "module_source" if module_source else "source_batch" if batch else "semantic"
        return result.structuredContent["result"][key]


if __name__ == "__main__":
    import rentgen_core

    if (sys.platform != "win32" or not sys.flags.isolated
            or not Path(rentgen_core.__file__).is_relative_to(Path(sys.executable).parent)):
        raise RuntimeError("Expected the isolated installed Windows Core")
    for key in tuple(os.environ):
        if key.upper() not in {"SYSTEMROOT", "WINDIR", "SYSTEMDRIVE", "COMSPEC", "PATHEXT", "PATH",
                              "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE", "TEMP", "TMP",
                              "USERPROFILE", "APPDATA", "LOCALAPPDATA"}:
            del os.environ[key]
    action, *args = sys.argv[1:]
    try:
        if action in {"sdk", "batch-sdk", "metadata-sdk", "text-sdk", "unlinked-sdk", "identity-sdk", "module-sdk", "verified-sdk"}:
            import asyncio
            async def run():
                async with asyncio.timeout(90):
                    return await sdk(args, batch=action == "batch-sdk", metadata=action == "metadata-sdk",
                                     text=action == "text-sdk", unlinked=action == "unlinked-sdk", identity=action == "identity-sdk",
                                     module_source=action in {"module-sdk","verified-sdk"}, verify_inputs=action == "verified-sdk")
            value = asyncio.run(run())
        elif action == "measure":
            value = measure(args)
        elif action == "count" and args[0] in {"source-batch", "semantic-query", "module-source"}:
            from rentgen_core import cli
            from rentgen_core.sources import SnapshotReadSession
            value = count_session_calls(cli.main, args, SnapshotReadSession)
        else:
            raise ValueError("Unknown probe")
    except Exception as exc:
        # The installed host may surface third party exceptions. Record only
        # a local line number and a closed set of categories.
        import traceback
        line = next((f.lineno for f in reversed(traceback.extract_tb(exc.__traceback__))
                     if f.filename == __file__), 0)
        category = type(exc).__name__
        value = dict(refused=category if category in {"ValueError", "RuntimeError", "OSError",
            "TypeError", "KeyError", "JSONDecodeError", "TimeoutExpired", "ExceptionGroup",
            "PermissionError", "TimeoutError", "FileNotFoundError", "AttributeError"} else "error", line=line)
    print(json.dumps(value, ensure_ascii=True, allow_nan=False))
