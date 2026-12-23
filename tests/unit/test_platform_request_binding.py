"""Exercise the producer/consumer contract without a native process or base."""

from contextlib import nullcontext
from types import SimpleNamespace
from uuid import uuid4

import pytest

from rentgen_core import metadata_apply_gate as gate, native_resources, platform_check
from rentgen_core.context import Principal
from rentgen_core.errors import CoreError


@pytest.fixture
def published(tmp_path, monkeypatch):
    # Retain the actual request and reservation serializers. Substitute only
    # Windows handles and disk accounting on this isolated test root.
    for name in ("_file_slot", "_pinned_archive_root", "pinned_directory"):
        monkeypatch.setattr(native_resources, name, lambda *args: nullcontext())
    monkeypatch.setattr(native_resources, "_archive_directory_exists", lambda _: False)
    monkeypatch.setattr(native_resources.DiskBudget, "check", lambda self, force:
                        self.last.update(project_bytes=0, run_bytes=0, free_bytes=2**40))
    operation = str(uuid4())
    run = tmp_path / "platform-checks" / operation
    admission = native_resources.reserve_run(tmp_path, run)
    project, executable = str(uuid4()), "a" * 64
    snapshot = dict(project_id=project, snapshot_id="b" * 64, manifest_hash="b" * 64)
    context = SimpleNamespace(project_id=project, principal=Principal("owner", "local_os"))
    binding = dict(source_ref=dict(snapshot=snapshot, layer_id="base",
                                  relative_path="CommonModules/C/Ext/Module.bsl", raw_sha256="f" * 64),
                   proposal_content_id="c" * 64, platform_executable=str(tmp_path / "1cv8.exe"),
                   platform_executable_sha256=executable, profile="native-compile-v1")
    preview = dict(project_id=project, preview=dict(snapshot=snapshot, layer_id="base"))
    saved = {}

    class StopAfterPublish(Exception):
        pass

    def capture(ctx, path, name, value):
        assert ctx is context and path == run and name == "request"
        saved[name] = value
        raise StopAfterPublish

    monkeypatch.setattr(platform_check, "write_record", capture)
    with pytest.raises(StopAfterPublish), platform_check._run_attempt(context, run, binding, admission=admission):
        pytest.fail("must stop before entering execution_resources")
    assert saved["request"]["admission"] == admission
    return saved, preview, operation, executable


def test_current_and_legacy_platform_request_for_same_preview(published):
    request = published[0]["request"]
    assert gate._request(*published) == request["input"]
    del request["admission"]
    assert gate._request(*published) == request["input"]


@pytest.mark.parametrize("change", [
    lambda q: q.update(admission=None),
    lambda q: q.update(another_policy={}),
    lambda q: q["admission"].update(policy="other"),
    lambda q: q["admission"].update(retention="evict"),
    lambda q: q["admission"].update(retained_run_limit=True),
    lambda q: q["admission"].update(retained_run_limit=256.0),
    lambda q: q["admission"].update(reserve_bytes=1),
    lambda q: q["admission"]["disk_limits"].update(entries=0),
    lambda q: q["admission"]["disk_limits"].update(other_limit=1),
    lambda q: q["admission"].pop("disk_limits"),
    lambda q: q["input"].update(profile="other"),
])
def test_reservation_cannot_expand_the_accepted_contract(published, change):
    change(published[0]["request"])
    with pytest.raises(CoreError) as error:
        gate._request(*published)
    assert error.value.code == "METADATA_GATE_INVALID"
