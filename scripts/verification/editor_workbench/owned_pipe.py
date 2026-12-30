"""One local, owner-only Windows pipe for the installed VSCodium trial."""
from contextlib import contextmanager
import ctypes as c
from ctypes import wintypes as w
import json
import math
import re
import secrets
import sys
import time


_PREFIX = "\\\\.\\pipe\\rentgen-owned-"
_REQUESTS = ("source", "compare", "return", "reopen")
_MAX_FRAME = 65536
_FIRST_INSTANCE = 0x00080000
_DUPLEX = 3
_REJECT_REMOTE = 8
_NOWAIT = 1
_CONNECTED, _LISTENING, _BROKEN_PIPE, _NO_DATA = 535, 536, 109, 232
_ALIVE = 258  # WAIT_TIMEOUT for a zero-length wait on a process handle.


class OwnedPipeError(RuntimeError):
    """No pipe names, client IDs or frame contents in CI diagnostics."""


def _require(ok, reason):
    if not ok:
        raise OwnedPipeError("OWNED_PIPE_" + reason)


class _Security(c.Structure):
    _fields_ = [("length", w.DWORD), ("descriptor", c.c_void_p), ("inherit", w.BOOL)]


def _kernel():
    _require(sys.platform == "win32" and c.sizeof(c.c_void_p) == 8, "HOST")
    api = c.WinDLL("kernel32", use_last_error=True, winmode=0x800)
    handle, ptr, number, count = w.HANDLE, c.c_void_p, w.DWORD, c.POINTER(w.DWORD)
    signatures = {
        "CreateNamedPipeW": ([w.LPCWSTR, number, number, number, number, number, number,
                              c.POINTER(_Security)], handle),
        "ConnectNamedPipe": ([handle, ptr], w.BOOL),
        "GetNamedPipeClientProcessId": ([handle, count], w.BOOL),
        "OpenProcess": ([number, w.BOOL, number], handle),
        "GetProcessId": ([handle], number),
        "IsProcessInJob": ([handle, handle, c.POINTER(w.BOOL)], w.BOOL),
        "WaitForSingleObject": ([handle, number], number),
        "PeekNamedPipe": ([handle, ptr, number, count, count, count], w.BOOL),
        "ReadFile": ([handle, ptr, number, count, ptr], w.BOOL),
        "WriteFile": ([handle, ptr, number, count, ptr], w.BOOL),
        "CloseHandle": ([handle], w.BOOL),
        "LocalFree": ([ptr], ptr),
    }
    for name, (args, result) in signatures.items():
        function = getattr(api, name)
        function.argtypes, function.restype = args, result
    return api


@contextmanager
def _owner_only(api):
    from rentgen_core.local_identity import current_windows_principal

    principal = current_windows_principal()
    sid = re.fullmatch(r"windows-sid:(S-1-[0-9]+(?:-[0-9]+){1,15})", principal.id)
    _require(principal.authority == "local_os" and sid, "OWNER")
    security = c.WinDLL("advapi32", use_last_error=True, winmode=0x800)
    convert = security.ConvertStringSecurityDescriptorToSecurityDescriptorW
    convert.argtypes = [w.LPCWSTR, w.DWORD, c.POINTER(c.c_void_p), c.POINTER(w.DWORD)]
    convert.restype = w.BOOL
    descriptor = c.c_void_p()
    _require(convert(f"O:{sid[1]}D:P(A;;GA;;;{sid[1]})", 1, c.byref(descriptor), None), "ACL")
    try:
        yield _Security(c.sizeof(_Security), descriptor, False)
    finally:
        _require(not api.LocalFree(descriptor), "ACL_FREE")


class OwnedPipe:
    """Open before creating OwnedProcess. The caller owns the Job and its wait."""

    def __init__(self, timeout=95):
        _require(type(timeout) in (int, float) and math.isfinite(timeout) and timeout > 0, "TIMEOUT")
        self._deadline = time.monotonic() + timeout
        self._name = _PREFIX + secrets.token_hex(32)
        self._handle = self._peer = self._child = None
        self._step = 0
        self._pending = self._closed = False

    @property
    def name(self):
        return self._name

    def remaining(self):
        seconds = self._deadline - time.monotonic()
        if seconds <= 0:
            self.close()
            raise OwnedPipeError("OWNED_PIPE_TIMEOUT")
        return seconds

    @contextmanager
    def _guard(self):
        try:
            _require(not self._closed, "CLOSED")
            self.remaining()
            yield
            self.remaining()
        except BaseException:
            self.close()
            raise

    def __enter__(self):
        with self._guard():
            _require(self._handle is None, "ORDER")
            self._api = _kernel()
            with _owner_only(self._api) as security:
                # Byte mode, one instance, no inherited handle. NOWAIT covers
                # connect, read and write, so partial traffic cannot reset or
                # outlive the same monotonic deadline.
                pipe = self._api.CreateNamedPipeW(
                    self.name, _DUPLEX | _FIRST_INSTANCE, _REJECT_REMOTE | _NOWAIT, 1,
                    _MAX_FRAME + 1, 32, 0, c.byref(security))
                _require(pipe not in (None, c.c_void_p(-1).value), "CREATE")
                self._handle = pipe
        return self

    def __exit__(self, *_):
        self.close()

    def close(self):
        self._closed = True
        ok = True
        for key in ("_handle", "_peer"):
            handle = getattr(self, key)
            if handle is not None:
                setattr(self, key, None)
                if not self._api.CloseHandle(handle):
                    ok = False
        _require(ok, "CLOSE")

    def _pause(self):
        time.sleep(min(0.01, self.remaining()))

    def _member(self, process, pid, job):
        member = w.BOOL()
        _require(process and pid and job and self._api.GetProcessId(process) == pid
                 and self._api.IsProcessInJob(process, job, c.byref(member)) and member.value
                 and self._api.WaitForSingleObject(process, 0) == _ALIVE, "PEER")

    def _pid(self):
        pid = w.DWORD()
        _require(self._api.GetNamedPipeClientProcessId(self._handle, c.byref(pid)) and pid.value, "PEER")
        return pid.value

    def _check_peer(self):
        # Keep the original process handle open throughout the exchange.
        self._member(self._peer, self._pid(), self._child.job.handle)

    def connect(self, child):
        with self._guard():
            _require(self._handle and self._child is None, "ORDER")
            self._member(child.handle, child.pid, child.job.handle)
            while True:
                self.remaining()
                if not self._api.ConnectNamedPipe(self._handle, None):
                    code = c.get_last_error()
                    if code == _CONNECTED:
                        break
                    _require(code == _LISTENING, "CONNECT")
                # A successful NOWAIT call can mean the listener was armed.
                self._pause()
                _require(self._api.WaitForSingleObject(child.handle, 0) == _ALIVE, "EXIT")
            self._child = child
            # SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION
            self._peer = self._api.OpenProcess(0x00101000, False, self._pid())
            self._check_peer()

    def _available(self):
        self.remaining()
        self._check_peer()
        size = w.DWORD()
        _require(self._api.PeekNamedPipe(self._handle, None, 0, None, c.byref(size), None),
                 "DISCONNECTED")
        return size.value

    def receive(self, operation):
        with self._guard():
            _require(self._peer and not self._pending and self._step < len(_REQUESTS)
                     and operation == _REQUESTS[self._step], "ORDER")
            expected = (operation + "\n").encode("ascii")
            while expected:
                size = self._available()
                if not size:
                    self._pause()
                    continue
                _require(size <= len(expected), "REQUEST")
                block, count = c.create_string_buffer(size), w.DWORD()
                _require(self._api.ReadFile(self._handle, block, size, c.byref(count), None)
                         and 0 < count.value <= size, "READ")
                _require(expected.startswith(block.raw[:count.value]), "REQUEST")
                expected = expected[count.value:]
            self._pending = True

    def answer(self, frame):
        with self._guard():
            _require(self._pending, "ORDER")
            _require(type(frame) is dict, "FRAME")
            try:
                raw = json.dumps(frame, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode()
            except (TypeError, ValueError, RecursionError):
                raise OwnedPipeError("OWNED_PIPE_FRAME") from None
            _require(len(raw) <= _MAX_FRAME, "FRAME")
            raw += b"\n"
            while raw:
                _require(self._available() == 0, "EXTRA_REQUEST")
                count = w.DWORD()
                _require(self._api.WriteFile(self._handle, raw, len(raw), c.byref(count), None)
                         and count.value <= len(raw), "WRITE")
                if count.value:
                    raw = raw[count.value:]
                else:
                    self._pause()
            self._step += 1
            self._pending = False

    def finish(self):
        with self._guard():
            _require(self._step == len(_REQUESTS) and not self._pending, "INCOMPLETE")
            # The peer destroys its socket after the refusal. Do not wait for
            # the editor to exit here, and never flush to a stalled client.
            byte, count = c.create_string_buffer(1), w.DWORD()
            while True:
                self.remaining()
                if self._api.ReadFile(self._handle, byte, 1, c.byref(count), None):
                    _require(not count.value, "EXTRA_REQUEST")
                else:
                    code = c.get_last_error()
                    if code == _BROKEN_PIPE:
                        break
                    _require(code == _NO_DATA, "DISCONNECTED")
                self._pause()
            self.close()
