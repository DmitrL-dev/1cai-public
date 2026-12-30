"""Verify one real VSCodium window against the same two owned Core inputs.

The installed Companion talks to the private socket. A separate development
extension observes the workbench without requesting the review from Core.
It reports hashes of lines, selection offsets and editor state, never content.
"""
import asyncio
from contextlib import asynccontextmanager
import hashlib
import json
import os
from pathlib import Path
import socket
import stat
import struct
import sys

HERE = Path(__file__).resolve().parent
DENIED = "PROJECT_FORBIDDEN"
WITHHELD = "Документ недоступен. После восстановления доступа откройте его заново."
STAGES = {"ENV", "EXTENSION", "ACTIVATE", "SOURCE", "SELECT", "COMPARE",
          "RETURN", "REOPEN", "CONCEAL", "RETRY", "TIMEOUT"}


def require(condition, label):
    if not condition:
        raise RuntimeError("OWNED_WINDOW_" + label)


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def verify_observation(observed, explanation, source_sha, install):
    if observed.get("error") in STAGES:
        raise RuntimeError("OWNED_WINDOW_" + observed["error"])
    lines = ["Сравнение Zword. Данные частичные.", explanation["location"],
             explanation["changed"], explanation["identical"], explanation["unconfirmed"],
             *explanation["limitations"], "Исполнение на платформе не проверялось."]
    require(len(lines) == 8 and explanation["partial"] is True, "EXPLANATION")
    expect = dict(schema=1, installed=True, active=True, ready=False, ownedReview=True,
                  api_version=install["api_version"], companion_version=install["companion_version"],
                  source_sha256=source_sha, review_lines_sha256=[digest(s.encode()) for s in lines],
                  columns=[1, 2], focus=[1, 2, 1],
                  selections=[[8, 27, 8, 17], [1, 4, 1, 31], [8, 27, 8, 17]],
                  revoked=DENIED, retry=DENIED, clean_open=[True, True],
                  concealed_sha256=[digest(WITHHELD.encode())] * 2)
    # JSON comparison distinguishes booleans from integers and refuses extra fields.
    require(json.dumps(observed, sort_keys=True) == json.dumps(expect, sort_keys=True), "OBSERVATION")
    return expect


def check_peer(channel, parent):
    pid, uid, _ = struct.unpack("3i", channel.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
    require(uid == os.getuid() and pid > 1, "PEER")
    # Require a descendant of this launch even if a separate Electron helper
    # starts its own process group. Check only the ancestry of the connecting PID.
    for _ in range(16):
        if pid == parent:
            return
        require(pid > 1, "PEER_ORIGIN")
        data = Path(f"/proc/{pid}/stat").read_bytes()
        pid = int(data.rsplit(b") ", 1)[1].split()[1])
    raise RuntimeError("OWNED_WINDOW_PEER_DEPTH")


def launch(root, profile, install, wasm_sha256, result):
    require(os.environ.get("DISPLAY") and os.environ.get("XAUTHORITY"), "DISPLAY")
    observer = root / "observer"
    observer.mkdir(mode=0o700)
    manifest = dict(name="owned-window-observer", publisher="rentgen", version="0.0.1",
                    main="./owned-window.cjs", engines=dict(vscode="^1.101.0"),
                    activationEvents=["onStartupFinished"])
    with (observer / "package.json").open("x", encoding="ascii") as stream:
        json.dump(manifest, stream)
    script = HERE / "owned-window.cjs"
    raw = script.read_bytes()
    require(not script.is_symlink() and 0 < len(raw) <= 32768, "OBSERVER")
    with (observer / script.name).open("xb") as stream:
        stream.write(raw)
    # No CI credentials, paths to inputs, analyzer configuration or editor
    # profile from the parent environment are passed to the editor.
    runtime = root / "xdg"
    runtime.mkdir(mode=0o700)
    env = dict(PATH="/usr/bin:/bin", HOME=str(root / "home"), TMPDIR=str(root / "tmp"),
               LANG="C.UTF-8", DISPLAY=os.environ["DISPLAY"], XAUTHORITY=os.environ["XAUTHORITY"],
               XDG_RUNTIME_DIR=str(runtime), GDK_BACKEND="x11",
               RENTGEN_OWNED_REVIEW_PROFILE=str(profile), RENTGEN_OWNED_REVIEW_WASM=wasm_sha256,
               RENTGEN_WINDOW_RESULT=str(result), RENTGEN_WINDOW_EXTENSION=str(install["extension_path"]))
    args = [install["binary"], "--user-data-dir", install["user_data"], "--extensions-dir",
            install["extensions"], "--extensionDevelopmentPath=" + str(observer),
            "--new-window", "--skip-welcome", "--skip-release-notes", "--disable-gpu",
            "--disable-updates", "--disable-telemetry"]
    return args, env, digest(raw)


async def close_tree(process):
    # Only the private launcher owns and reaps all editor descendants,
    # including helpers which create a separate session.
    if process.returncode is not None:
        return process.returncode == 0
    try:
        process.terminate()
    except ProcessLookupError:
        pass
    await asyncio.wait_for(process.wait(), timeout=10)
    return False


class Window:
    def __init__(self, process, result, reader, writer, decoder, install=None):
        self.process, self.result, self.decoder = process, result, decoder
        self.reader, self.writer = reader, writer
        self.operations = iter(("source", "compare", "return", "reopen"))
        self.complete = None
        self.install = install

    def fail(self, label):
        if self.result.is_file() and not self.result.is_symlink() and self.result.stat().st_size <= 4096:
            error = self.decoder(self.result.read_bytes()).get("error")
            if isinstance(error, str) and error in STAGES:
                raise RuntimeError("OWNED_WINDOW_" + error)
        raise RuntimeError("OWNED_WINDOW_" + label)

    async def receive(self, operation):
        require(next(self.operations, None) == operation, "ORDER")
        if await self.reader.readline() != (operation + "\n").encode("ascii"):
            # Give the observer time to record its bounded failure code.
            try:
                await asyncio.wait_for(self.process.wait(), 4)
            except TimeoutError:
                pass
            self.fail("REQUEST_" + operation.upper())

    async def answer(self, frame):
        raw = json.dumps(frame, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode()
        require(0 < len(raw) <= 65536, "FRAME")
        self.writer.write(raw + b"\n")
        await self.writer.drain()

    async def finish(self, explanation, source_sha):
        require(next(self.operations, None) is None and self.complete is None, "INCOMPLETE")
        # The extension closes its own channel after consuming the refusal.
        require(await self.reader.read(1) == b"", "EXTRA_REQUEST")
        status = await self.process.wait()
        if status or not self.result.exists():
            self.fail("EXIT")
        info = self.result.lstat()
        require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and 0 < info.st_size <= 4096, "RECEIPT")
        self.complete = verify_observation(self.decoder(self.result.read_bytes()), explanation, source_sha, self.install)


@asynccontextmanager
async def open_window(temp, binding):
    require(sys.platform == "linux" and os.getuid() != 0 and os.environ.get("GITHUB_ACTIONS") == "true"
            and temp == Path(os.environ["RUNNER_TEMP"]).resolve(strict=True), "HOST")
    sys.path.insert(0, str(HERE))
    try:
        import linux_install
    finally:
        sys.path.pop(0)
    root, profile = temp / "owned-codium", temp / "owned-editor-wasm"
    vsix = profile / "source.vsix"
    expected = binding["vsix_sha256"]
    verifier = linux_install.binding
    require(binding["context"] == verifier.context() and not binding["editor_launched"], "ORIGIN")
    wasm = binding["windows_wasm_sha256"]
    require(digest(verifier.read(profile / "workbench.wasm", 4 * verifier.MIB)) == wasm, "WASM")
    checked = linux_install.verify(root, vsix, expected)
    result = root / "observed.json"
    require(not result.exists() and not result.is_symlink(), "NEW_OBSERVATION")
    args, env, observer = launch(root, profile, checked, wasm, result)
    require(verifier.git("show", "HEAD:scripts/verification/editor_workbench/owned-window.cjs")
            == (root / "observer/owned-window.cjs").read_bytes(), "OBSERVER_SOURCE")
    address = profile / "core.sock"
    require(stat.S_IMODE(profile.lstat().st_mode) == 0o700 and len(os.fsencode(address)) < 108, "PROFILE")
    connected = asyncio.get_running_loop().create_future()

    def accept(reader, writer):
        if connected.done():
            writer.close()
        else:
            connected.set_result((reader, writer))

    require(not os.path.lexists(address), "NEW_SOCKET")
    server = await asyncio.start_unix_server(accept, path=str(address), limit=32)
    launched = writer = None
    try:
        address.chmod(0o600)
        launched = await asyncio.create_subprocess_exec(
            "/usr/bin/python3", "-I", "-B", HERE / "linux_tree.py", "95", *args,
            cwd=root, env=env, start_new_session=True,
            stdin=asyncio.subprocess.DEVNULL, stdout=asyncio.subprocess.DEVNULL,
            stderr=asyncio.subprocess.DEVNULL)
        async with asyncio.timeout(110):
            exit_waiter = asyncio.create_task(launched.wait())
            try:
                done, _ = await asyncio.wait([connected, exit_waiter], return_when=asyncio.FIRST_COMPLETED)
                if connected not in done:
                    Window(launched, result, None, None, verifier.decoded).fail("LAUNCH")
                reader, writer = connected.result()
                server.close()
                check_peer(writer.get_extra_info("socket"), launched.pid)
                window = Window(launched, result, reader, writer, verifier.decoded, checked["install"])
                yield window
                require(window.complete is not None, "NO_OBSERVATION")
            finally:
                exit_waiter.cancel()
                await asyncio.gather(exit_waiter, return_exceptions=True)
    finally:
        server.close()
        if writer is None and connected.done() and not connected.cancelled():
            _, writer = connected.result()
        if writer is not None:
            writer.close()
        if launched is not None:
            clean_exit = await close_tree(launched)
        await server.wait_closed()
    require(clean_exit, "FORCED_EXIT")
    require(linux_install.verify(root, vsix, expected) == checked, "INSTALL_CHANGED")
    require(digest(verifier.read(profile / "workbench.wasm", 4 * verifier.MIB)) == wasm
            and digest(verifier.read(root / "observer/owned-window.cjs", 32768)) == observer, "BYTES_CHANGED")
    window.receipt = dict(schema=1, scope="installed-owned-review-vscodium-linux-x64",
                          install=checked["install"], observer_sha256=observer, wasm_sha256=wasm,
                          observation=window.complete, process_tree_closed=True,
                          installed_bytes_rechecked=True, native_session=False)
