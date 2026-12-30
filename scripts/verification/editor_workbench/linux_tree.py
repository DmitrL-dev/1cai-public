"""Linux CPython 3.10+. Run one CI command and reap descendants across setsid()."""
import ctypes
import os
from pathlib import Path
import signal
import sys
import time


PR_SET_PDEATHSIG = 1
PR_SET_CHILD_SUBREAPER = 36
WAIT_FLAGS = os.WNOHANG | 0x40000000  # Linux __WALL includes clone children.
CHILDREN = Path("/proc/thread-self/children")
FAILED = 125
cancelled = 0


def cancel(number, _frame):
    global cancelled
    cancelled = cancelled or 128 + number


def watch(leader, seconds):
    deadline = time.monotonic() + seconds
    result = None
    while not cancelled and time.monotonic() < deadline:
        try:
            pid, status = os.waitpid(-1, WAIT_FLAGS)
        except ChildProcessError:
            return FAILED if result is None else result
        if pid == leader:
            code = os.waitstatus_to_exitcode(status)
            result = code if code >= 0 else 128 - code
            deadline = time.monotonic() + 4  # Let Electron helpers finish normally.
        elif not pid:
            time.sleep(0.04)
    return result or cancelled or (124 if result is None else FAILED)


def signal_children(number):
    # This single-threaded subreaper is the only waiter. No listed direct
    # child can have its PID recycled between this snapshot and pidfd_open.
    try:
        children = CHILDREN.read_bytes().split()
    except OSError:
        return  # Retry in drain without replacing the command's exit status.
    for pid in children:
        try:
            fd = os.pidfd_open(int(pid))
            try:
                signal.pidfd_send_signal(fd, number)
            finally:
                os.close(fd)
        except OSError:
            # Continue with siblings. Only ECHILD can confirm final cleanup.
            continue


def drain():
    started = time.monotonic()
    sent_term = False
    while time.monotonic() - started < 5:
        try:
            pid, _ = os.waitpid(-1, WAIT_FLAGS)
        except ChildProcessError:
            return True
        if pid:
            continue
        if not sent_term:
            signal_children(signal.SIGTERM)
            sent_term = True
        elif time.monotonic() - started >= 1:
            # Each exit may give us newly adopted children in other sessions.
            signal_children(signal.SIGKILL)
        time.sleep(0.04)
    return False


def main(args):
    if sys.platform != "linux" or len(args) < 2 or not os.path.isabs(args[1]):
        return FAILED
    seconds = int(args[0])
    if seconds <= 0 or CHILDREN.read_bytes().strip():
        return FAILED
    parent = os.getppid()
    signal.signal(signal.SIGCHLD, signal.SIG_DFL)
    signal.signal(signal.SIGTERM, cancel)
    signal.signal(signal.SIGINT, cancel)
    libc = ctypes.CDLL(None)
    if (libc.prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) != 0
            or libc.prctl(PR_SET_PDEATHSIG, signal.SIGTERM, 0, 0, 0) != 0
            or os.getppid() != parent):
        return FAILED
    # Reject an unsupported kernel before starting anything.
    fd = os.pidfd_open(os.getpid())
    try:
        signal.pidfd_send_signal(fd, 0)
    finally:
        os.close(fd)
    if cancelled:
        return cancelled
    actions = [(os.POSIX_SPAWN_OPEN, 0, os.devnull, os.O_RDWR, 0),
               (os.POSIX_SPAWN_DUP2, 0, 1), (os.POSIX_SPAWN_DUP2, 0, 2)]
    leader = os.posix_spawn(args[1], args[1:], os.environ, setsid=True, file_actions=actions)
    result = FAILED
    try:
        result = watch(leader, seconds)
    finally:
        if not drain():
            print("OWNED_EDITOR_TREE_REMAINS", file=sys.stderr)
            result = result or FAILED
    return result or cancelled


if __name__ == "__main__":
    try:
        status = main(sys.argv[1:])
    except Exception:
        status = FAILED
    if status:
        print(f"OWNED_EDITOR_TREE_EXIT {status}", file=sys.stderr)
    sys.exit(status)
