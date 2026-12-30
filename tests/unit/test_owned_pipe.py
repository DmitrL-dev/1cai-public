"""The pipe's Windows tests use real clients in independent process Jobs."""
import os
import re
import subprocess
import sys
from types import SimpleNamespace

import pytest

from scripts.verification.editor_workbench import owned_pipe as transport


windows = pytest.mark.skipif(sys.platform != "win32", reason="Windows named pipe")


def test_pipe_local_name_and_finite_timeout():
    pattern = re.escape(r"\\.\pipe\rentgen-owned-") + "[0-9a-f]{64}"
    assert re.fullmatch(pattern, transport.OwnedPipe().name)
    for invalid in (None, True, 0, -1, float("nan"), float("inf")):
        with pytest.raises(transport.OwnedPipeError, match="^OWNED_PIPE_TIMEOUT$"):
            transport.OwnedPipe(invalid)


def test_pipe_is_local_noninheritable_and_grants_only_the_process_sid(monkeypatch):
    from rentgen_core import local_identity

    sid = "S-1-5-21-1-2-3-1001"
    token = SimpleNamespace(authority="local_os", id="windows-sid:" + sid)
    monkeypatch.setattr(local_identity, "current_windows_principal", lambda: token)

    def convert(text, revision, result, _):
        assert text == f"O:{sid}D:P(A;;GA;;;{sid})" and revision == 1
        result._obj.value = 42
        return True

    def create(name, access, mode, instances, *args):
        assert (access, mode, instances) == (0x80003, 0x9, 1)
        security = args[-1]._obj
        assert security.descriptor == 42 and not security.inherit
        return 43

    advapi = SimpleNamespace(ConvertStringSecurityDescriptorToSecurityDescriptorW=convert)
    monkeypatch.setattr(transport.c, "WinDLL", lambda *a, **kw: advapi, raising=False)
    monkeypatch.setattr(transport, "_kernel", lambda: SimpleNamespace(
        CreateNamedPipeW=create, LocalFree=lambda _: None, CloseHandle=lambda _: True))
    with transport.OwnedPipe():
        pass
    token.id += ")(A;;GA;;;WD"
    with pytest.raises(transport.OwnedPipeError, match="^OWNED_PIPE_OWNER$"):
        with transport.OwnedPipe():
            pytest.fail("unvalidated owner")


def test_expiry_closes_both_handles_even_during_a_partial_request(monkeypatch):
    ticks = iter([0, 1, 2, 3, 4])
    monkeypatch.setattr(transport, "time", SimpleNamespace(
        monotonic=lambda: next(ticks), sleep=lambda _: None))
    pipe = transport.OwnedPipe(timeout=4)
    closed = []

    def read(handle, block, size, count, _):
        block.raw = b"s"
        count._obj.value = 1
        return True

    pipe._api = SimpleNamespace(CloseHandle=lambda h: closed.append(h) or True, ReadFile=read)
    pipe._handle, pipe._peer = 11, 22
    sizes = iter([1, 0, 0, 0])
    pipe._available = lambda: next(sizes)
    with pytest.raises(transport.OwnedPipeError, match="^OWNED_PIPE_TIMEOUT$"):
        pipe.receive("source")
    assert closed == [11, 22]
    with pytest.raises(transport.OwnedPipeError, match="^OWNED_PIPE_CLOSED$"):
        pipe.receive("source")


@pytest.mark.parametrize("value", ["я" * 32765, float("nan"), {"sensitive"}],
                         ids=["utf8-limit", "non-finite", "non-json"])
def test_reject_invalid_or_oversize_utf8_before_sending(value):
    pipe = transport.OwnedPipe()
    pipe._pending = True
    with pytest.raises(transport.OwnedPipeError, match="^OWNED_PIPE_FRAME$"):
        pipe.answer({"x": value})
    with pytest.raises(transport.OwnedPipeError, match="^OWNED_PIPE_CLOSED$"):
        pipe.answer({"x": 1})


def test_requires_four_ordered_exchanges():
    pipe = transport.OwnedPipe()
    with pytest.raises(transport.OwnedPipeError, match="^OWNED_PIPE_INCOMPLETE$"):
        pipe.finish()
    with pytest.raises(transport.OwnedPipeError, match="^OWNED_PIPE_ORDER$"):
        transport.OwnedPipe().answer({})
    pipe = transport.OwnedPipe()
    pipe._api, pipe._peer = SimpleNamespace(CloseHandle=lambda _: True), 1
    with pytest.raises(transport.OwnedPipeError, match="^OWNED_PIPE_ORDER$"):
        pipe.receive("compare")


_CLIENT = r"""
import _winapi as api, sys
handle = api.CreateFile(sys.argv[1], api.GENERIC_READ | api.GENERIC_WRITE,
                        0, 0, api.OPEN_EXISTING, 0, 0)
try:
    for action in ("source", "compare", "return", "reopen"):
        if sys.argv[2] == "early":
            api.WriteFile(handle, b"source\ncompare\n")
        else:
            api.WriteFile(handle, action[:1].encode())
            api.WriteFile(handle, action[1:].encode() + b"\n")
        data = b""
        while not data.endswith(b"\n"):
            part, error = api.ReadFile(handle, 65537)
            assert part and not error
            data += part
        assert data == b'{"x":"' + b"\xd1\x8f" * 32764 + b'"}\n'
    if sys.argv[2] == "extra":
        api.WriteFile(handle, b"sensitive\n")
finally:
    api.CloseHandle(handle)
"""


def _start(sink, script, *args):
    from rentgen_core.native_process import OwnedProcess

    command = subprocess.list2cmdline([sys.executable, "-I", "-B", "-c", script, *args])
    return OwnedProcess(command, sys.executable, sink, sink)


@windows
def test_single_local_instance(monkeypatch):
    with transport.OwnedPipe() as pipe:
        monkeypatch.setattr(transport.secrets, "token_hex", lambda _: pipe.name[-64:])
        with pytest.raises(transport.OwnedPipeError, match="^OWNED_PIPE_CREATE$"):
            with transport.OwnedPipe():
                pytest.fail("second server created")


@windows
def test_same_account_client_from_another_job_is_rejected_before_read():
    with open(os.devnull, "wb") as sink, transport.OwnedPipe(timeout=15) as pipe:
        with _start(sink, "import time; time.sleep(30)") as owner:
            with _start(sink, _CLIENT, pipe.name, "foreign"):
                with pytest.raises(transport.OwnedPipeError, match="^OWNED_PIPE_PEER$"):
                    pipe.connect(owner)
                assert pipe._handle is pipe._peer is None


@windows
@pytest.mark.parametrize("mode", ["valid", "early", "extra"])
def test_descendant_and_bounded_frames(mode, tmp_path):
    # The real client is a descendant. Its parent stays alive beyond socket EOF.
    release = tmp_path / "release"
    launcher = """import os, subprocess, sys, time
subprocess.run([sys.executable, "-I", "-B", "-c", *sys.argv[2:]], timeout=30, check=True)
deadline = time.monotonic() + 30
while not os.path.exists(sys.argv[1]):
    assert time.monotonic() < deadline
    time.sleep(0.01)
"""
    with open(os.devnull, "wb") as sink, transport.OwnedPipe(timeout=15) as pipe:
        with _start(sink, launcher, str(release), _CLIENT, pipe.name, mode) as owner:
            pipe.connect(owner)
            if mode == "early":
                with pytest.raises(transport.OwnedPipeError, match="^OWNED_PIPE_REQUEST$"):
                    pipe.receive("source")
                return
            for action in ("source", "compare", "return", "reopen"):
                pipe.receive(action)
                pipe.answer({"x": "я" * 32764})
            if mode == "extra":
                with pytest.raises(transport.OwnedPipeError, match="^OWNED_PIPE_EXTRA_REQUEST$"):
                    pipe.finish()
            else:
                pipe.finish()
                assert owner.poll() is None
            assert pipe._handle is pipe._peer is None
            release.touch()
            assert owner.wait(timeout=pipe.remaining()) == 0
