"""Test-only access to the installed Core Windows Job owner and official MCP SDK."""

import ctypes
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryFile
import time


def measure(args):
    from rentgen_core.native_process import OwnedProcess, _Accounting, _Extended, _api

    exe = Path(args[0])
    if not exe.is_absolute() or exe.name not in {"rentgen-semantic.exe", "python.exe"}:
        raise ValueError("Expected a trusted absolute benchmark executable")
    line = subprocess.list2cmdline(args)
    with TemporaryFile() as out, TemporaryFile() as err:
        start = time.perf_counter_ns()
        with OwnedProcess(line, exe, out, err, cwd=Path.cwd()) as child:
            code = child.wait(timeout=180)
            elapsed = (time.perf_counter_ns() - start) // 1000
            memory, accounting = _Extended(), _Accounting()
            for field, data in [(9, memory), (1, accounting)]:
                if not _api().QueryInformationJobObject(child.job.handle, field, ctypes.byref(data),
                                                        ctypes.sizeof(data), None):
                    raise ctypes.WinError()
            if code or accounting.active or not memory.peak_job:
                raise RuntimeError("Expected a successful, drained, measured Job")
        out.seek(0)
        raw = out.read(2 * 1024**2 + 2)
        if len(raw) > 2 * 1024**2 + 1:
            raise RuntimeError("Oversized benchmark output")
    return dict(elapsed_us=elapsed, peak_job_bytes=memory.peak_job, processes=accounting.total,
                payload=json.loads(raw))


async def sdk(args):
    from mcp import ClientSession, StdioServerParameters
    from mcp.client.stdio import stdio_client

    tool = "rentgen_semantic_query"
    project, snapshot, target, *options = args
    server = StdioServerParameters(command=sys.executable, args=[
        "-I", "-B", "-X", "utf8", "-m", "rentgen_core.stdio_mcp",
        "--project", project, "--allow-tool", tool, *options])
    async with stdio_client(server) as (read, write), ClientSession(read, write) as session:
        await session.initialize()
        tools = (await session.list_tools()).tools
        if [t.name for t in tools] != [tool] or tools[0].annotations.readOnlyHint is not True:
            raise RuntimeError("Scoped SDK inventory differs")
        query = dict(project_id=project, snapshot_id=snapshot, query="references", path=target, name="Probe")
        for change, code in [({"project_id": "00000000-0000-4000-8000-000000000000"}, "MCP_PROJECT_FORBIDDEN"),
                             ({"cache": "forbidden"}, "INVALID_ARGUMENT")]:
            denied = await session.call_tool(tool, query | change)
            if not denied.isError or denied.structuredContent["error"]["code"] != code:
                raise RuntimeError("Expected a protected MCP refusal")
        result = await session.call_tool(tool, query)
        if (result.isError or json.loads(result.content[0].text) != result.structuredContent
                or result.meta and "rentgenOutputScope" in result.meta):
            raise RuntimeError("Installed SDK representations differ")
        return result.structuredContent["result"]["semantic"]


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
    if action == "sdk":
        import asyncio
        async def run():
            async with asyncio.timeout(90):
                return await sdk(args)
        value = asyncio.run(run())
    elif action == "measure":
        value = measure(args)
    else:
        raise ValueError("Unknown probe")
    print(json.dumps(value, ensure_ascii=True, allow_nan=False))
