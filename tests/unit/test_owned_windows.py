"""Synthetic handoff checks only. No editor, Core process, Git or native code."""
import base64
from copy import deepcopy
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
from types import SimpleNamespace
from zipfile import ZipFile, ZipInfo

import pytest

from scripts.verification.editor_workbench import owned_window as observer, owned_windows as bridge


FIXTURES = Path(__file__).resolve().parents[2] / "rust/platform-research/fixtures"
PROJECT = "8914d24d-55d9-4eac-b217-efb7e65e1c53"
CALLER = "CommonModules/Shipping/Ext/Module.bsl"
ARCHIVE = "base/CommonTemplates/Delivery/Ext/Template.bin"
TEMPLATE = "18000000-0000-4000-8000-000000000009"
XML = (f'<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><CommonTemplate uuid="{TEMPLATE}">'
       '<Properties><Name>Delivery</Name></Properties></CommonTemplate></MetaDataObject>').encode()


@pytest.mark.parametrize("mode,rc,out,err,expected", [
    ("window", 1, b"", b"OWNED_EDITOR_BINDING_MISMATCH\r\n", "OWNED_EDITOR_BINDING_MISMATCH"),
    ("window", 1, b"", b"OWNED_PIPE_FRAME\n", "OWNED_PIPE_FRAME"),
    ("window", 1, b"", b"OWNED_BRIDGE_INIT_STDERR\n", "OWNED_BRIDGE_INIT_STDERR"),
    ("window", 1, b"", b"OWNED_LOCAL_STEP_123\n", "OWNED_LOCAL_STEP_123"),
    ("init", 1, b"", b"OWNED_LOCAL_PROGRESS\r\n", "OWNED_LOCAL_PROGRESS"),
    ("init", 0, b"{}", b"OWNED_LOCAL_ACCESS\n", "OWNED_BRIDGE_INIT_STDERR"),
    ("init", 1, b"", b"OWNED_EDITOR_BINDING_MISMATCH", "OWNED_BRIDGE_INIT_OUTPUT"),
    ("revoke", 1, b"private", b"OWNED_LOCAL_FILE\n", "OWNED_BRIDGE_REVOKE_MIXED"),
    ("restore", 1, b"", b"", "OWNED_BRIDGE_RESTORE_EXIT"),
    ("read", 1, b"", b"OWNED_LOCAL_F\xffILE\n", "OWNED_BRIDGE_READ_OUTPUT"),
    ("read", 1, b"", b"OWNED_LOCAL_FILE\n\n", "OWNED_BRIDGE_READ_OUTPUT"),
    ("read", 1, b"", b"OWNED_LOCAL_SECRET\n", "OWNED_BRIDGE_READ_OUTPUT"),
    ("window", 1, b"", b"OWNED_WINDOW_SECRET\n", "OWNED_BRIDGE_WINDOW_OUTPUT"),
    ("window", 1, b"", b"private\nOWNED_PIPE_FRAME\n", "OWNED_BRIDGE_WINDOW_OUTPUT"),
])
def test_private_failure_is_one_safe_code(monkeypatch, mode, rc, out, err, expected):
    result = SimpleNamespace(returncode=rc, stdout=out, stderr=err)
    monkeypatch.setattr(bridge.subprocess, "run", lambda *args, **kwargs: result)
    with pytest.raises(RuntimeError) as failure:
        bridge.private_call([], None, {}, {}, 1, mode)
    assert str(failure.value) == expected
    assert bridge.safe_code(expected, True)


def test_private_timeout_and_frame_limit_include_line_break(monkeypatch):
    def expired(*args, **kwargs):
        raise bridge.subprocess.TimeoutExpired("private-path", 1)

    monkeypatch.setattr(bridge.subprocess, "run", expired)
    with pytest.raises(RuntimeError, match="^OWNED_BRIDGE_READ_TIMEOUT$"):
        bridge.private_call([], None, {}, {}, 1, "read")
    result = SimpleNamespace(returncode=0, stdout=b"{}" + b" " * 65533 + b"\n", stderr=b"")
    monkeypatch.setattr(bridge.subprocess, "run", lambda *args, **kwargs: result)
    assert bridge.private_call([], None, {}, {}, 1, "read") == {}
    result.stdout += b"\n"
    with pytest.raises(ValueError, match="^OWNED_BRIDGE_SIZE$"):
        bridge.private_call([], None, {}, {}, 1, "read")


def test_binding_captures_git_warnings(monkeypatch):
    result = SimpleNamespace(returncode=0, stdout=b"commit", stderr=b"")

    def fake(*args, **kwargs):
        assert kwargs["capture_output"] is True and kwargs["cwd"] == bridge.ROOT
        return result

    monkeypatch.setattr(bridge.wire.subprocess, "run", fake)
    assert bridge.wire.git("rev-parse", "HEAD") == b"commit"
    for result.returncode, result.stderr in ((0, b"private\n"), (1, b"")):
        with pytest.raises(ValueError, match="^OWNED_EDITOR_BINDING_MISMATCH$"):
            bridge.wire.git("rev-parse", "HEAD")


def digest(value):
    return sha256(value.encode() if isinstance(value, str) else value).hexdigest()


def compact(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()


def packed(entries):
    data = BytesIO()
    with ZipFile(data, "w") as package:
        for name, raw in entries.items():
            entry = ZipInfo(name, (2020, 1, 1, 0, 0, 0))
            entry.create_system = 3
            entry.external_attr = 0o100600 << 16
            package.writestr(entry, raw)
    return data.getvalue()


def editor_receipt(pin, transfer, source, explanation):
    binding = dict(**deepcopy(pin["origin"]), transfer=transfer.copy(), archive_bytes=pin["bytes"],
                   archive_sha256=pin["sha256"], scope="owned-windows-editor-bytes-under-linux-node",
                   linux_wasm_sha256=digest("linux"), windows_wasm_sha256=digest("windows"),
                   input_sha256=digest("inputs"), source_inventory_sha256=digest("inventory"), editor_launched=False)
    lines = ["Сравнение Zword. Данные частичные.", explanation["location"], explanation["changed"],
             explanation["identical"], explanation["unconfirmed"], *explanation["limitations"],
             "Исполнение на платформе не проверялось."]
    observation = dict(schema=1, installed=True, active=True, ready=False, ownedReview=True,
                       api_version="1.135.0", companion_version="0.1.21", source_sha256=digest(source),
                       review_lines_sha256=list(map(digest, lines)), columns=[1, 2], focus=[1, 2, 1],
                       selections=[[8, 27, 8, 17], [1, 4, 1, 31], [8, 27, 8, 17]],
                       retry="PROJECT_FORBIDDEN", revoked="PROJECT_FORBIDDEN", clean_open=[True, True],
                       concealed_sha256=[digest("Документ недоступен. После восстановления доступа откройте его заново.")] * 2)
    window = dict(schema=1, scope="installed-owned-review-vscodium-linux-x64", native_session=False,
                  install=dict(vsix_sha256=binding["vsix_sha256"], companion_id="rentgen.project-companion",
                               api_version="1.135.0", companion_version="0.1.21"),
                  wasm_sha256=binding["windows_wasm_sha256"], observation=observation,
                  process_tree_closed=True, installed_bytes_rechecked=True)
    return dict(binding=binding, window=window, linux_projection_sha256=digest("presentation"),
                windows_projection_sha256=digest("presentation"))


@pytest.fixture
def handoff(tmp_path, monkeypatch):
    caller = (FIXTURES / "attached.bsl").read_bytes()
    manifest = (FIXTURES / "MANIFEST.XML").read_bytes()

    def committed(*args):
        assert args == ("show", "HEAD:rust/platform-research/fixtures/attached.bsl")
        return caller

    monkeypatch.setattr(bridge.wire, "git", committed)
    actual = dict(repository="example/owned", source="a" * 40, tree="b" * 40, run="81/2")
    transfer, kit, module, evidence = [dict(id=str(i), sha256=digest(str(i))) for i in range(1, 5)]
    origin = dict(context=actual.copy(), kit=kit, module=module, evidence=evidence, vsix_sha256=digest("vsix"))
    editor = packed({"origin.json": compact(origin), "workbench.wasm": b"windows", "NOTICES.txt": b"fixture",
                     "acceptance.json": b'{"accepted":true}', "wasm-build.json": b'{"schema":1}'})
    pin = dict(origin=origin, bytes=len(editor), sha256=digest(editor))
    files = {"Module.bsl": caller, "Delivery.xml": XML}
    sides = {}
    details = dict(project_id=PROJECT, revision=2, source_revision=1)
    lines = caller.decode().splitlines()
    for key in ("old", "new"):
        binary = ("inert fixture " + key).encode()
        payload = files[key + ".bin"] = packed({"delivery.so": binary, "MANIFEST.XML": manifest})
        selected = dict(sha256=digest(binary), manifest_sha256=digest(manifest), bytes=len(binary))
        sides[key] = dict(snapshot=digest("linux-" + key), archive_sha256=digest(payload), selected=selected)
        details[key] = dict(
            schema=1, profile="owned-delivery-archive-linux-x86_64", project_id=PROJECT,
            snapshot_id=digest("windows-" + key), runtime_observed=False, analyzer_started=False,
            selected=selected.copy(), archive=dict(source=ARCHIVE, raw_sha256=digest(payload), bytes=len(payload),
                                                   manifest_member="MANIFEST.XML", component_member="delivery.so"),
            template_declaration=dict(source="base/CommonTemplates/Delivery.xml", raw_sha256=digest(XML),
                                      uuid=TEMPLATE, name="Delivery", source_format="designer_xml", payload_verified=True),
            callsite=dict(source="base/" + CALLER, raw_sha256=digest(caller), line=9, column=14, confirmed=None,
                          method="РассчитатьСрок", receiver="Доставка",
                          attachment=dict(template="Delivery", alias="Route", line=2, column=5),
                          candidates=[dict(name=lines[n-1].split('"')[1], line=n, column=lines[n-1].index('"') + 1)
                                      for n in (4, 6)]))
    current = details["new"]["snapshot_id"]
    ref = dict(snapshot=dict(project_id=PROJECT, snapshot_id=current, manifest_hash=current),
               layer_id="base", relative_path=CALLER, raw_sha256=digest(caller))
    source = dict(ref=ref, encoding="base64", data=base64.b64encode(caller).decode(),
                  raw_sha256=digest(caller), size_bytes=len(caller))
    explanation = dict(schema=1, partial=True, location="Строка 9. Подключение на строке 2.",
                       changed="Изменения по данным Zword — rentgen_delivery_days.",
                       identical="Совпадения по данным Zword — rentgen_delivery_fee.",
                       limitations=["Индекс старой версии неполный.", "Индекс новой версии неполный."],
                       unconfirmed="Связь вызова с экспортом не подтверждена.")
    comparison = [dict(view=view, inferred=["rentgen_delivery_" + name], diff_id=digest("diff"),
                       partial_causes=2, partial_codes=["old_function_index_partial", "new_function_index_partial"])
                  for view, name in (("changed", "days"), ("identical", "fee"))]
    review = dict(schema=1, source=actual["source"], tree=actual["tree"], run=actual["run"],
                  zword="9c1c018516588125ae42fa8869b19bb490ae880b", review_id=digest("linux-review"),
                  runtime_observed=False, analyzer_started=False, call_to_export_confirmed=False,
                  revoked="PROJECT_FORBIDDEN", cancelled="OPERATION_INTERRUPTED", sides=sides,
                  explanation=explanation, comparison=comparison,
                  editor=editor_receipt(pin, transfer, caller, explanation))
    files["owned-review.json"] = compact(review) + b"\n"
    folder = tmp_path / "owned-fixture"
    folder.mkdir()
    for name, data in files.items():
        (folder / name).write_bytes(data)
    stamp = dict(context=actual.copy(), files={name: digest(data) for name, data in files.items()})
    return SimpleNamespace(folder=folder, actual=actual, pin=pin, transfer=transfer, review=review, stamp=stamp,
                           reading=dict(metadata=details, source=source))


def inventory(h):
    return bridge.inventory(h.folder, h.actual, h.pin, h.transfer)


def refused(code):
    return pytest.raises(ValueError, match=f"^OWNED_BRIDGE_{code}$")


def test_same_attempt_and_distinct_artifact_roles(handoff):
    h = handoff
    assert inventory(h) == (h.stamp, h.review, h.review["editor"]["binding"])
    binding = h.review["editor"]["binding"]
    for other in (dict(run="81/1"), dict(tree="c" * 40), dict(repository="example/other")):
        with pytest.raises(ValueError, match="^OWNED_EDITOR_BINDING_MISMATCH$"):
            bridge.picks(dict(h.actual, **other), h.pin, h.transfer, h.review)
    with pytest.raises(ValueError, match="^OWNED_EDITOR_BINDING_MISMATCH$"):
        bridge.picks(h.actual, h.pin, binding["kit"], h.review)
    for change in (dict(kit=binding["module"], module=binding["kit"]), dict(transfer=binding["evidence"]),
                   dict(private_field="omitted"), dict(editor_launched=True),
                   dict(archive_sha256=digest("foreign")), dict(archive_bytes=h.pin["bytes"] + 1)):
        editor = dict(h.review["editor"], binding=dict(binding, **change))
        with refused("EDITOR"):
            bridge.picks(h.actual, h.pin, h.transfer, dict(h.review, editor=editor))


def test_linux_receipt_rejects_unbound_results_and_incomplete_window(handoff):
    h = handoff
    for change in (dict(run="81/1"), dict(source="f" * 40), dict(zword="0" * 40), dict(runtime_observed=True),
                   dict(call_to_export_confirmed=True), dict(analyzer_started=True), dict(revoked="AVAILABLE"),
                   dict(editor=dict(h.review["editor"], windows_projection_sha256=digest("other")))):
        with refused("PROVENANCE"):
            bridge.picks(h.actual, h.pin, h.transfer, dict(h.review, **change))
    without_window = deepcopy(h.review)
    del without_window["editor"]["window"]
    with refused("LINUX_WINDOW"):
        bridge.picks(h.actual, h.pin, h.transfer, without_window)
    for change in (dict(active=False), dict(focus=[1, 2]), dict(retry="AVAILABLE"),
                   dict(review_lines_sha256=[digest("line")] * 7),
                   dict(review_lines_sha256=[digest("line")] * 7 + ["F" * 64])):
        review = deepcopy(h.review)
        review["editor"]["window"]["observation"].update(change)
        with refused("LINUX_WINDOW"):
            bridge.picks(h.actual, h.pin, h.transfer, review)
    h.review["sides"]["old"]["selected"] = h.review["sides"]["new"]["selected"]
    with refused("SELECTION"):
        bridge.picks(h.actual, h.pin, h.transfer, h.review)


@pytest.mark.parametrize("name", ["old.bin", "new.bin", "Module.bsl"])
def test_inventory_checks_both_archives_and_the_committed_caller(handoff, name):
    h = handoff
    if name == "Module.bsl":
        data = "Другой вызов\n".encode()
        h.review["editor"]["window"]["observation"]["source_sha256"] = digest(data)
        (h.folder / "owned-review.json").write_bytes(compact(h.review))
    else:
        data = (h.folder / ("new.bin" if name == "old.bin" else "old.bin")).read_bytes()
    (h.folder / name).write_bytes(data)
    with refused("INPUTS"):
        inventory(h)


def test_inventory_rejects_unexpected_file_and_duplicate_keys(handoff):
    h = handoff
    (h.folder / "other").write_bytes(b"extra")
    with refused("ENTRIES"):
        inventory(h)
    (h.folder / "other").unlink()
    (h.folder / "owned-review.json").write_bytes(b'{"schema":1,' + compact(h.review)[1:])
    with pytest.raises(ValueError, match="^OWNED_EDITOR_BINDING_MISMATCH$"):
        inventory(h)


def test_windows_projection_uses_local_snapshots_and_canonical_utf8(handoff):
    h = handoff
    stamp, review, _ = inventory(h)
    report, pins = bridge.projection(review, stamp, h.reading)
    details = h.reading["metadata"]
    sides = {k: dict(snapshot=details[k]["snapshot_id"], archive_sha256=stamp["files"][k + ".bin"],
                     selected=details[k]["selected"]) for k in ("old", "new")}
    identity = dict(schema="owned-delivery-windows-projection-v1", project_id=PROJECT, inputs=h.stamp,
                    linux_review_id=h.review["review_id"], sides=sides,
                    linux_projection_sha256=h.review["editor"]["linux_projection_sha256"])
    local_id = digest(compact(identity))
    assert local_id != h.review["review_id"]
    assert report == dict(schema=1, review_id=local_id, profile="owned-delivery-review-linux-x86_64",
                          project_id=PROJECT, zword=h.review["zword"], **sides, archive_source=ARCHIVE,
                          template_declaration=details["new"]["template_declaration"],
                          callsite=details["new"]["callsite"], comparison=h.review["comparison"],
                          explanation=h.review["explanation"], analyzer_started=False,
                          runtime_observed=False, call_to_export_confirmed=False)
    assert pins == dict(previous_snapshot=sides["old"]["snapshot"], review_id=local_id,
                        report_sha256=digest(compact(report)))
    assert pins["report_sha256"] != stamp["files"]["owned-review.json"]
    assert bridge.canonical({"я": {"р": None, "а": False}, "a": "Ёж"}) == '{"a":"Ёж","я":{"а":false,"р":null}}'.encode()
    assert bridge.canonical(report) == compact(report)
    assert "РассчитатьСрок".encode() in compact(report)
    assert bridge.projection(review, stamp, h.reading) == (report, pins)
    assert review == h.review and stamp == h.stamp


def test_stamp_binds_exact_linux_receipt_bytes_before_any_local_id_is_reused(handoff):
    h = handoff
    first, pins = bridge.projection(h.review, h.stamp, h.reading)
    path = h.folder / "owned-review.json"
    path.write_bytes(compact(h.review))  # Same JSON, without the original LF.
    second_stamp, same_review, _ = inventory(h)
    assert same_review == h.review
    assert {k for k, v in second_stamp["files"].items() if v != h.stamp["files"][k]} == {"owned-review.json"}
    # The orchestrator compares stamps before accepting a transfer. Even if
    # independently sealed, these bytes cannot yield the previous identity.
    second, new_pins = bridge.projection(same_review, second_stamp, h.reading)
    assert new_pins["review_id"] != pins["review_id"]
    assert new_pins["report_sha256"] != pins["report_sha256"]
    assert second == dict(first, review_id=new_pins["review_id"])


def test_attest_refuses_reused_role_and_changed_receipt_before_reading_products(handoff, monkeypatch):
    h = handoff
    producers = {"SEMANTIC": h.pin["origin"]["module"], "FIXTURE": dict(id="6", sha256=digest("fixture"))}
    monkeypatch.setattr(bridge, "expected", lambda: (h.actual, h.pin, h.transfer))
    monkeypatch.setattr(bridge.wire, "producer", producers.__getitem__)
    monkeypatch.setattr(bridge, "products", lambda *_: pytest.fail("Unverified product lookup"))
    monkeypatch.setenv("OWNED_LINUX_STAMP", compact(h.stamp).decode())
    with refused("REUSED_ID"):
        bridge.attest(h.folder.parent)
    producers["SEMANTIC"] = dict(id="5", sha256=digest("semantic"))
    (h.folder / "owned-review.json").write_bytes(compact(h.review))
    with refused("STAMP"):
        bridge.attest(h.folder.parent)


def test_other_authorized_windows_project_gets_its_own_identity(handoff):
    h = handoff
    original, pins = bridge.projection(h.review, h.stamp, h.reading)
    reading = deepcopy(h.reading)
    project = "a084c453-e6f3-4d22-8e1c-b42f8344ff80"
    reading["metadata"]["project_id"] = project
    for key in ("old", "new"):
        reading["metadata"][key].update(project_id=project, snapshot_id=digest("another-" + key))
    reading["source"]["ref"]["snapshot"].update(project_id=project, snapshot_id=digest("another-new"),
                                               manifest_hash=digest("another-new"))
    other, other_pins = bridge.projection(h.review, h.stamp, reading)
    assert other["project_id"] == project and other["explanation"] == original["explanation"]
    assert all(other_pins[key] != pins[key] for key in ("review_id", "previous_snapshot", "report_sha256"))


@pytest.mark.parametrize(("path", "change", "code"), [
    ("metadata", dict(project_id="11111111-1111-4111-8111-111111111111"), "PROJECT"),
    ("metadata", dict(project_id=PROJECT.upper()), "PROJECT"),
    ("metadata", dict(revision=1), "PROJECT"),
    ("metadata", dict(revision=2.0), "PROJECT"),
    ("metadata", dict(source_revision=True), "PROJECT"),
    ("metadata", dict(source_revision=2), "PROJECT"),
    ("metadata.old", dict(project_id="other"), "ARCHIVE"),
    ("metadata.new", dict(analyzer_started=True), "ARCHIVE"),
    ("metadata.old", dict(runtime_observed=True), "ARCHIVE"),
    ("metadata.old.selected", dict(sha256=digest("different")), "ARCHIVE"),
    ("metadata.new.archive", dict(raw_sha256=digest("different")), "ARCHIVE"),
    ("metadata.old.archive", dict(source="base/other.bin"), "ARCHIVE"),
    ("metadata.new.callsite", dict(line=10), "CALLER"),
    ("metadata.old.template_declaration", dict(uuid=PROJECT), "CALLER"),
    ("metadata.old", dict(snapshot_id=digest("windows-new")), "PAIR"),
    ("metadata.new", dict(snapshot_id=digest("linux-old")), "PAIR"),
    ("source.ref", dict(raw_sha256=digest("other")), "SOURCE"),
    ("source.ref", dict(layer_id="other"), "SOURCE"),
    ("source.ref", dict(relative_path="Other/Module.bsl"), "SOURCE"),
    ("source.ref", dict(extra=True), "SOURCE"),
    ("source.ref.snapshot", dict(project_id="other"), "SOURCE"),
    ("source.ref.snapshot", dict(manifest_hash=digest("windows-old")), "SOURCE"),
    ("source.ref.snapshot", dict(snapshot_id=digest("windows-old")), "SOURCE"),
])
def test_local_review_requires_the_authorized_pair_and_complete_source_ref(handoff, path, change, code):
    h = handoff
    item = h.reading
    for key in path.split("."):
        item = item[key]
    item.update(change)
    with refused(code):
        bridge.projection(h.review, h.stamp, h.reading)


def test_archive_roles_and_descriptor_bytes_are_bound_to_the_inventory(handoff):
    h = handoff
    details = h.reading["metadata"]
    swapped = dict(details, old=details["new"], new=details["old"])
    with refused("ARCHIVE"):
        bridge.projection(h.review, h.stamp, dict(h.reading, metadata=swapped))
    (h.folder / "Delivery.xml").write_bytes(XML + b"\n")
    other, review, _ = inventory(h)
    assert other != h.stamp
    with refused("CALLER"):
        bridge.projection(review, other, h.reading)


def test_public_result_allows_only_checked_window_observations(handoff):
    stamp, review, binding = inventory(handoff)
    report, local = bridge.projection(review, stamp, handoff.reading)
    linux = review["editor"]["window"]
    chain = dict(semantic=dict(id="5", sha256=digest("semantic")), fixture=dict(id="6", sha256=digest("fixture")))
    pins = dict(workbench_wasm_sha256=binding["windows_wasm_sha256"], editor_exe_sha256=digest("editor"),
                vsix_sha256=binding["vsix_sha256"])
    desktop = SimpleNamespace(shared=observer, COMPANION="rentgen.project-companion",
                              PIN=dict(version="1.135.06055", api_version="1.135.0", sha256=digest("editor.zip")))
    install = dict(linux["install"], version=desktop.PIN["version"], commit="f" * 40,
                   archive_sha256=desktop.PIN["sha256"], editor_exe_sha256=pins["editor_exe_sha256"],
                   editor_tree_sha256=digest("editor tree"), companion_tree_sha256=digest("companion tree"))
    jobs = {name: dict(exit_code=0, active_before_owned_cleanup=0, cleanup_complete=True)
            for name in ("install", "window")}
    window = dict(deepcopy(linux), scope="installed-owned-review-vscodium-windows-x64", install=install, jobs=jobs,
                  observer_sha256=digest((bridge.HERE / "owned-window.cjs").read_bytes()))
    result = dict(schema=1, scope=bridge.SCHEME, **stamp, binding=binding, artifacts=chain, window=window,
                  linux_review_id=review["review_id"], linux_projection_sha256=review["editor"]["linux_projection_sha256"],
                  local_review_id=local["review_id"], report_sha256=local["report_sha256"],
                  local_snapshots=[report[k]["snapshot"] for k in ("old", "new")],
                  authorizations=["init", "read", "read", "read", "revoke", "read", "restore", "read"],
                  linux_lines_matched=True, restored=True, revoked=bridge.DENIED, engine_started_on_windows=False,
                  runtime_observed=False, call_to_export_confirmed=False, native_session=False, release_authority=False)

    def verify(candidate, reading=handoff.reading):
        bridge.public_result(candidate, stamp, review, binding, chain, pins, desktop, reading=reading)

    verify(result)
    with refused("READBACK"):
        verify(result, bridge.DENIED)
    changed = deepcopy(handoff.reading)
    for side in ("old", "new"):
        changed["metadata"][side]["callsite"]["method"] = "Other"
    with refused("IDENTITY"):
        verify(result, changed)
    for keys, change, code in (
        ((), dict(extra=True), "RECEIPT"), ((), dict(schema=True), "RECEIPT"),
        ((), dict(bootstrap_authorizations=["read"]), "RECEIPT"),
        ((), dict(local_snapshots=result["local_snapshots"][::-1]), "IDENTITY"),
        ((), dict(local_snapshots=tuple(result["local_snapshots"])), "IDENTITY"),
        ((), dict(local_snapshots=[digest("other"), result["local_snapshots"][1]]), "IDENTITY"),
        ((), dict(local_review_id=digest("other")), "IDENTITY"),
        ((), dict(report_sha256=digest("other")), "IDENTITY"),
        ((), dict(report_sha256=True), "IDENTITY"),
        (("context",), dict(source="c" * 40), "RECEIPT"),
        (("binding",), dict(editor_launched=0), "RECEIPT"),
        (("binding",), dict(archive_bytes=float(binding["archive_bytes"])), "RECEIPT"),
        (("binding", "kit"), dict(path=r"D:\private\kit.zip"), "RECEIPT"),
        (("window",), dict(schema=True), "WINDOW"),
        (("window",), dict(raw_event={}), "WINDOW"),
        (("window", "install"), dict(path=r"D:\private\editor"), "INSTALL"),
        (("window", "jobs", "install"), dict(exit_code=1), "JOB"),
        (("window", "jobs", "install"), dict(exit_code=False), "JOB"),
        (("window", "jobs", "install"), dict(exit_code=0.0), "JOB"),
        (("window", "jobs", "window"), dict(pid=123), "JOB"),
        (("window", "jobs", "window"), dict(cleanup_complete=False), "JOB"),
        (("window", "jobs", "window"), dict(active_before_owned_cleanup=-1), "JOB"),
    ):
        candidate = deepcopy(result)
        target = candidate
        for key in keys:
            target = target[key]
        target.update(change)
        with refused(code):
            verify(candidate)
    for change in (dict(event={"path": r"D:\private\Module.bsl"}), dict(source_sha256=digest("other")),
                   dict(review_lines_sha256=list(reversed(window["observation"]["review_lines_sha256"])))):
        with pytest.raises(RuntimeError, match="^OWNED_WINDOW_OBSERVATION$"):
            verify(dict(result, window=dict(window, observation=dict(window["observation"], **change))))
    linux["observation"]["review_lines_sha256"][0] = digest("different Linux line")
    with refused("LINES"):
        verify(result)


def test_workspace_removed_before_publication_and_on_failure(tmp_path):
    other = tmp_path / "owned-fixture"
    other.mkdir()
    with bridge._workspace(tmp_path) as (work, _):
        (work / "profile").mkdir()
        (work / "profile/private").write_bytes(b"private")
    assert not work.exists() and other.is_dir()
    with pytest.raises(RuntimeError, match="window failed"):
        with bridge._workspace(tmp_path) as (work, _):
            (work / "evidence").mkdir()
            raise RuntimeError("window failed")
    assert not work.exists() and other.is_dir()


def test_cleanup_refuses_replaced_directory_even_with_the_expected_layout(tmp_path):
    moved = tmp_path / "original"
    with refused("WORKSPACE_CHANGED"):
        with bridge._workspace(tmp_path) as (work, _):
            work.rename(moved)
            (work / "profile").mkdir(parents=True)
            (work / "profile/unrelated").write_bytes(b"keep")
    assert moved.is_dir() and (work / "profile/unrelated").read_bytes() == b"keep"


def test_cleanup_rejects_an_alias_before_removing_any_files(tmp_path):
    other = tmp_path / "unrelated"
    other.write_bytes(b"keep")
    with refused("WORKSPACE_CHANGED"):
        with bridge._workspace(tmp_path) as (work, _):
            (work / "profile").mkdir()
            (work / "profile/private").write_bytes(b"private")
            (work / "profile/alias").hardlink_to(other)
    assert (work / "profile/private").read_bytes() == b"private"
    assert (work / "profile/alias").samefile(other) and other.read_bytes() == b"keep"
