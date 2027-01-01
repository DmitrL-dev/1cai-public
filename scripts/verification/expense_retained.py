"""Revoke a real reader between DAP requests on two owned Linux snapshots.

The verifier owns the installations and both disposable projects. A single
read-only profile is used by both adapters. Only hashes, counts and observed
protocol states belong in the receipt.
"""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from uuid import UUID, uuid4


DENIED = "DAP_ACCESS_DENIED"
EXAMPLE = Path("rust/posting-core/examples/retained_dap.rs")
PROBE = Path("scripts/verification/expense_retained.py")


def load_helpers():
    folder = Path(__file__).resolve().parent
    sys.path.insert(0, str(folder))
    try:
        import expense_saved_build as build
        import expense_dap as dap
    finally:
        sys.path.pop(0)
    for module in build, dap:
        assert Path(module.__file__).resolve() == folder / (module.__name__ + ".py")
    return build, dap


def invoke(build, python, identity, command, *arguments, denied=False):
    result = subprocess.run([python, "-I", "-B", "-X", "utf8", "-m", "rentgen_core", command,
                             "--identity-profile", identity, *arguments],
                            cwd=python.parents[2], env=build.runtime_env(), stdin=subprocess.DEVNULL,
                            capture_output=True, timeout=30)
    assert not result.stderr and len(result.stdout) <= 2 * 1024**2
    body = json.loads(result.stdout)
    if denied:
        assert result.returncode == 2 and set(body) == {"error"}
        detail = body["error"]
        token = detail["request_id"]
        assert str(UUID(token)) == token
        assert detail == dict(code="PROJECT_FORBIDDEN", message="Project permissions are insufficient",
                              request_id=token, details={})
        return
    assert result.returncode == 0 and set(body) == {"request_id", "result"}, command
    return body["result"]


def compile_host(build, stage, folder, inputs, target):
    proof = inputs["proof"]
    stamp = f"v1:{proof['build_inputs_id']}:{proof['saved_sha256']}"
    env = dict(os.environ, CARGO_TARGET_DIR=str(target), CARGO_NET_OFFLINE="true", CARGO_INCREMENTAL="0",
               CARGO_PROFILE_DEV_DEBUG="0", **{build.STAMP: stamp})
    stream = subprocess.check_output(["cargo", "+1.92.0", "build", "--locked", "--offline", "--example",
                                     "retained_dap", "--message-format=json-render-diagnostics", "--manifest-path",
                                     build.PRODUCT / "Cargo.toml"], cwd=stage, env=env, timeout=150)
    messages = [json.loads(line) for line in stream.splitlines()]
    assert messages[-1] == {"reason": "build-finished", "success": True}
    item, = [r for r in messages if r["reason"] == "compiler-artifact" and r.get("executable")
             and r["target"]["kind"] == ["example"] and r["target"]["name"] == "retained_dap"]
    program = target / "debug/examples/retained_dap"
    assert item["fresh"] is False and Path(item["executable"]) == program
    dest = folder / "test-host"
    assert not dest.exists() and not dest.is_symlink()
    shutil.copyfile(program, dest)
    dest.chmod(0o500)
    assert build.file_hash(program) == build.file_hash(dest)
    return dest


class Project:
    def __init__(self, build, folder, scanner, wheel, library, helper, shared, stage):
        folder.mkdir(mode=0o700)
        self.build = build
        self.python = folder / "env/bin/python"
        self.root = folder / "project"
        self.shared = shared
        self.library = library
        self.inputs = build.from_core(folder, wheel, scanner, library, helper)[0]
        self.item = self.inputs["selection"]
        snapshot = self.item["source_ref"]["snapshot"]
        self.args = ["--registry", self.root / "registry.sqlite3", "--project", snapshot["project_id"]]
        self.owner = self.root / "profile/identity.json"
        self.initial = self.admin("project-head")
        assert self.initial["snapshot"] == snapshot
        if not shared.exists():
            invoke(build, self.python, shared, "identity-init")
        self.reader = invoke(build, self.python, shared, "identity")
        owner = invoke(build, self.python, self.owner, "identity")
        assert owner != self.reader and self.reader["authority"] == owner["authority"] == "local_os"
        assert all(p["id"].endswith(":uid:" + str(os.getuid())) for p in (owner, self.reader))
        self.actor = owner
        roster = self.admin("membership-list")
        assert roster["project_id"] == self.args[-1] and roster["next_after"] is None
        entry, = roster["memberships"]
        assert entry["principal"] == owner
        assert type(roster["revision"]) is int and roster["revision"] == 0
        self.grants = [roster["revision"]]
        (self.root / "reader-cache").mkdir(mode=0o700)
        for name, obj in [("reader", self.reader), ("permissions", ["project:read"]), ("admitted", self.inputs)]:
            with (self.root / (name + ".json")).open("xb") as out:
                out.write(build.canonical(obj))
        self.program = compile_host(build, stage, folder, self.inputs, folder.parent / "target")
        self.argv = [self.program, self.python, library, build.file_hash(library), self.shared]
        self.proof = self.inputs["proof"]
        self.facts = dict(build_inputs_id=self.proof["build_inputs_id"], module_input_id=self.proof["module_input_id"],
                          source_set_id=self.item["source_set"]["source_set_id"], executable_sha256=build.file_hash(self.program),
                          source_sha256=self.proof["saved_sha256"])
        self.check_module(False)
        self.change(True)

    @property
    def current(self):
        return self.grants[-1]

    def admin(self, name, *args):
        return invoke(self.build, self.python, self.owner, name, *self.args, *args)

    def change(self, present):
        assert present == (self.current % 2 == 0)
        operation = str(uuid4())
        args = ["--principal-json", self.root / "reader.json", "--operation-id", operation,
                "--expected-revision", str(self.current)]
        if present:
            args.extend(["--permissions-json", self.root / "permissions.json"])
        result = self.admin("membership-set" if present else "membership-revoke", *args)
        assert type(result["revision"]) is int and result["revision"] == self.current + 1
        assert result == self.admin("membership-receipt", "--operation-id", operation)
        assert result["target"] == self.reader and result["actor"] == self.actor
        assert result["project_id"] == self.args[-1] and result["operation_id"] == operation
        assert result["outcome"] == "committed" and result["changed"] is True
        assert result["after" if present else "before"] == ["project:read"]
        assert result["before" if present else "after"] is None
        self.grants.append(result["revision"])
        self.check_module(present)

    def check_module(self, present):
        # Independently confirm the reader's access through installed Core.
        page = invoke(self.build, self.python, self.shared, "module-source", *self.args, "--snapshot",
                      self.item["identity"]["snapshot"], "--path", self.item["identity"]["path"],
                      "--semantic-module", self.library, "--semantic-sha256", self.argv[3],
                      "--semantic-cache", self.root / "reader-cache", "--verify-inputs", denied=not present)
        if present:
            assert page["module_source"]["identity"] == self.item["identity"]
            assert page["module_source"]["source_set"] == self.item["source_set"]
            assert page["module_source"]["verification"] == self.proof["verification"]

    def check(self):
        assert self.admin("project-head") == self.initial
        assert self.admin("membership-list")["revision"] == self.current
        assert not any((self.root / p).exists() for p in ("preview", "source", "bsl-scan"))
        assert self.build.file_hash(self.program) == self.facts["executable_sha256"]
        assert (self.root / "admitted.json").read_bytes() == self.build.canonical(self.inputs)


@contextmanager
def stopped(dap, project):
    # Each delivery invokes installed Core, and the peer remains live for
    # several membership operations in the other project.
    build = project.build
    with dap.child(project.argv, cwd=project.root, env=build.runtime_env(), timeout=200) as streams:
        client = dap.Client(*streams, source_sha256=project.facts["source_sha256"])
        pins = dict(buildInputsId=project.facts["build_inputs_id"])
        client.source["adapterData"] = pins
        client.call("initialize", adapterID="rentgen-expense")
        launch = client.send("launch", sourceSha256=project.facts["source_sha256"], **pins,
                             scenarioSha256=build.file_hash(build.PRODUCT / "fixtures/expense.json"))
        client.event("initialized")
        assert client.event("loadedSource") == dict(reason="new", source=client.source)
        point = client.call("setBreakpoints", source=client.source, breakpoints=[dict(line=93)])
        assert point["breakpoints"] == [dict(verified=True, id=93, line=93, source=client.source)]
        client.call("configurationDone")
        client.response("launch", launch)
        assert client.event("stopped") == dict(reason="breakpoint", threadId=1,
                                               allThreadsStopped=True, hitBreakpointIds=[93])
        values = inspect(client, build.MODULE.read_bytes())
        yield client, values, streams[0]


def inspect(client, raw):
    source = client.call("source", source=client.source, sourceReference=1)
    assert source["content"].encode("utf-8") == raw
    stack = client.call("stackTrace", threadId=1)["stackFrames"]
    assert [frame["line"] for frame in stack] == [93, 48]
    assert [frame["name"] for frame in stack] == ["ПрименитьКоманду", "РассчитатьШаги"]
    for frame in stack:
        client.check_source(frame["source"])
    scope, = client.call("scopes", frameId=stack[0]["id"])["scopes"]
    ref = scope["variablesReference"]
    assert type(ref) is int and ref > 0
    variables = client.call("variables", variablesReference=ref)["variables"]
    values = {row["name"]: json.loads(row["value"]) for row in variables}
    assert len(values) == len(variables) and values["Пара.Ключ"] == "CABLE"
    assert (values["Пара.Значение"], values["Остатки[Пара.Ключ]"]) == (110000, 107500)
    return ref, stack, variables


def deny(client, command, **args):
    request = client.send(command, **args)
    first = client.received + 1
    failed = client.receive()
    assert failed["success"] is False and type(failed["request_seq"]) is int
    assert failed == dict(type="response", command=command, success=False,
                          request_seq=request, seq=first, message=DENIED)
    terminal = client.receive()
    assert terminal == dict(type="event", event="terminated", seq=first + 1, body={})
    return [failed, terminal]


def observe_revocation(build, dap, one, peer):
    raw = build.MODULE.read_bytes()
    assert one.reader == peer.reader and one.args[-1] != peer.args[-1]
    assert one.facts["source_sha256"] == peer.facts["source_sha256"] == build.digest(raw)
    for key in ("build_inputs_id", "executable_sha256", "module_input_id", "source_set_id"):
        assert one.facts[key] != peer.facts[key]
    with stopped(dap, peer) as (other, stable, survivor):
        with stopped(dap, one) as (first, point, process):
            assert survivor.pid != process.pid and survivor.poll() is process.poll() is None
            assert point[0] == stable[0] and first.source != other.source
            one.change(False)
            hidden = deny(first, "source", source=first.source, sourceReference=1)
        assert process.returncode == 0 and inspect(other, raw) == stable
        # No request bytes are necessary to reject a new client.
        blocked = subprocess.run(one.argv, input=b"", cwd=one.root, env=build.runtime_env(),
                                 capture_output=True, timeout=30)
        assert blocked.returncode == 2 and not blocked.stdout and blocked.stderr == b"DAP_ACCESS_DENIED\n"
        one.change(True)
        with stopped(dap, one) as (second, reloaded, process):
            assert point == reloaded and survivor.poll() is process.poll() is None
            # The adapter sees no intervening request while the owner
            # revokes and restores the same permissions and snapshot.
            one.change(False)
            one.change(True)
            replaced = deny(second, "variables", variablesReference=reloaded[0])
        assert process.returncode == 0 and inspect(other, raw) == stable
        with stopped(dap, one) as (fresh, latest, process):
            assert latest == point and survivor.poll() is process.poll() is None
            fresh.call("disconnect")
        assert process.returncode == 0 and inspect(other, raw) == stable
        other.call("disconnect")
    assert survivor.returncode == 0
    one.check()
    peer.check()
    locals_at_stop = {row["name"]: json.loads(row["value"]) for row in point[2]}
    return dict(projects=[one.facts, peer.facts], grants=[one.grants, peer.grants],
                stopped=[f["line"] for f in point[1]], requested_milli=locals_at_stop["Пара.Значение"],
                available_milli=locals_at_stop["Остатки[Пара.Ключ]"],
                denied=[hidden, replaced], blocked_open=True, survivor_reads=4, reader_shared=True,
                same_os_user=True, clean_exits=4, reopened_after_each=True, original_detached=True)


def main():
    if not __debug__:
        raise RuntimeError("Assertions required")
    build, dap = load_helpers()
    assert sys.flags.isolated and sys.dont_write_bytecode and build.STAMP not in os.environ
    assert sys.platform == "linux" and os.getuid() and os.uname().machine == "x86_64"
    assert sys.version_info[:2] == (3, 11) and os.environ["CARGO_NET_OFFLINE"] == "true"
    commit = os.environ["GITHUB_SHA"]
    run = f"{os.environ['GITHUB_RUN_ID']}/{os.environ['GITHUB_RUN_ATTEMPT']}"
    tree = subprocess.check_output(["git", "rev-parse", "HEAD^{tree}"]).decode().strip()
    assert os.environ["GITHUB_REF"] == "refs/heads/main" and os.environ["GITHUB_EVENT_NAME"] == "push"
    assert subprocess.check_output(["git", "rev-parse", "HEAD"]).decode().strip() == commit
    source = EXAMPLE.read_bytes()
    assert source == subprocess.check_output(["git", "show", f"{commit}:{EXAMPLE}"])
    scanner, library, helper = [Path(os.environ[key]) for key in
                                ("RENTGEN_TEST_LINUX_SCANNER", "RENTGEN_SEMANTIC_MODULE", "RENTGEN_PAIRED_SOURCES")]
    wheel, = (Path("dist").resolve()).glob("rentgen_core-*-py3-none-any.whl")
    path = Path("output/saved-expense.json")
    direct = build.checked_report(path, commit, tree, run, os.environ["RENTGEN_DIRECT_REPORT_SHA256"],
                                  "rentgen.expense.saved-build/1")
    inputs = dict(wheel_sha256=wheel, scanner_sha256=scanner, semantic_sha256=library, helper_sha256=helper,
                  lock_sha256=build.PRODUCT / "Cargo.lock", scenario_sha256=build.PRODUCT / "fixtures/expense.json")
    assert all(build.file_hash(file) == direct[key] for key, file in inputs.items())
    with TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="retained-dap-") as dest:
        root = Path(dest)
        stage = root / "builder"
        build.checkout(stage, commit)
        with (stage / EXAMPLE).open("xb") as example:
            example.write(source)
        profile = root / "reader/identity.json"
        projects = [Project(build, root / label, scanner, wheel, library, helper, profile, stage)
                    for label in ("first", "peer")]
        initial = build.file_hash(profile)
        observation = observe_revocation(build, dap, *projects)
        assert initial == build.file_hash(profile)
    assert all(build.file_hash(file) == direct[key] for key, file in inputs.items())
    result = dict(schema=1, scope="linux-installed-snapshot-dap", source_commit=commit, source_tree=tree, run=run,
                  direct_sha256=build.file_hash(path), verifier_sha256=build.file_hash(PROBE),
                  client_sha256=build.file_hash(Path(dap.__file__)), host_sha256=build.digest(source),
                  **{key: direct[key] for key in inputs}, **observation,
                  native_session=False, database_applied=False, release_authority=False)
    print(build.canonical(result).decode())


if __name__ == "__main__":
    main()
