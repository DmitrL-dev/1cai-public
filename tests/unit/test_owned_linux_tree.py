"""Exercise the real Linux supervisor without making pytest a subreaper."""
from pathlib import Path
import subprocess
import sys
import time

import pytest


pytestmark = pytest.mark.skipif(sys.platform != "linux", reason="Linux subreaper and pidfds required")
SCRIPT = Path(__file__).resolve().parents[2] / "scripts/verification/editor_workbench/linux_tree.py"
PYTHON = ["/usr/bin/python3", "-I", "-B"]
PROBE = """
import os, signal, sys, time
from pathlib import Path

mode = sys.argv[1]
owner, leader = os.getppid(), os.getpid()
assert os.getsid(0) == leader and os.environ["EXPECTED_CWD"] == os.getcwd()
os.write(1, b"private output")
os.write(2, b"private diagnostic")
signal.signal(signal.SIGTERM, signal.SIG_IGN)
if os.fork():
    if mode in ("timeout", "terminate"):
        time.sleep(20)
    os._exit(17 if mode == "failed" else 0)
os.setsid()
if mode == "clean":
    deadline = time.monotonic() + 3
    while os.getppid() != owner and time.monotonic() < deadline:
        time.sleep(.02)
    assert os.getppid() == owner
    time.sleep(.1)
    Path("finished").write_text(str(owner))
    os._exit(0)
detached = os.getpid()
if not os.fork():
    os.setsid()
    Path("pending").write_text(f"{leader} {detached} {os.getpid()}")
    Path("pending").rename("ready")
time.sleep(20)
"""


def launch(folder, mode):
    budget = "3" if mode == "timeout" else "12"
    return subprocess.Popen([*PYTHON, SCRIPT, budget, *PYTHON, "-c", PROBE, mode],
                            cwd=folder, env={"EXPECTED_CWD": str(folder)}, start_new_session=True,
                            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)


def test_detached_helper_finishes_under_the_private_subreaper(tmp_path):
    with launch(tmp_path, "clean") as supervisor:
        assert supervisor.communicate(timeout=15) == (b"", b"")
        assert supervisor.returncode == 0
        assert int((tmp_path / "finished").read_text()) == supervisor.pid


@pytest.mark.parametrize(("mode", "code"), [("terminate", 143), ("timeout", 124),
                                          ("lingering", 125), ("failed", 17)])
def test_forced_cleanup_reaps_separate_sessions_and_preserves_first_error(tmp_path, mode, code):
    ready = tmp_path / "ready"
    with subprocess.Popen([*PYTHON, "-c", "import time; time.sleep(30)"], cwd=tmp_path) as sibling:
        try:
            with launch(tmp_path, mode) as supervisor:
                if mode == "terminate":
                    deadline = time.monotonic() + 5
                    while not ready.exists() and time.monotonic() < deadline and supervisor.poll() is None:
                        time.sleep(.02)
                    assert ready.exists()
                    supervisor.terminate()
                output = supervisor.communicate(timeout=15)
                assert supervisor.returncode == code
                assert output == (b"", f"OWNED_EDITOR_TREE_EXIT {code}\n".encode())
                children = [int(pid) for pid in ready.read_text().split()]
                assert len(set(children)) == 3
                assert all(not Path(f"/proc/{pid}").exists() for pid in children)
                assert sibling.poll() is None
        finally:
            sibling.terminate()
