"""Reject invalid handoffs before any editor-supplied WASM is instantiated."""
from io import BytesIO
import os
from pathlib import Path
import stat
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

import pytest
import yaml

from scripts.verification import owned_editor_binding as binding


def refused():
    return pytest.raises(ValueError, match="^OWNED_EDITOR_BINDING_MISMATCH$")


def test_editor_check_requires_tagged_main_and_a_single_producer_in_this_run():
    workflows = binding.ROOT / ".github/workflows"
    core = yaml.safe_load((workflows / "core-ci.yml").read_text("utf-8"))
    owned = yaml.safe_load((workflows / "owned-component.yml").read_text("utf-8"))
    assert owned["permissions"] == core["permissions"] == {"contents": "read"}
    call = core["jobs"]["owned-editor"]
    assert call["if"] == ("github.event_name == 'push' && github.ref == 'refs/heads/main' && "
                          "contains(github.event.head_commit.message, '[owned-editor]')")
    assert call["needs"] == "native-editor-workbench" and call["uses"] == "./.github/workflows/owned-component.yml"
    assert call["with"]["require_editor"] is True
    triggers = owned.get("on", owned.get(True))
    assert triggers["push"]["branches"] == ["main"] and "workflow_dispatch" in triggers
    assert set(triggers["workflow_call"]["inputs"]) == set(call["with"])
    download, = [step for step in owned["jobs"]["linux"]["steps"]
                 if "actions/download-artifact@" in step.get("uses", "")]
    assert download["if"] == "inputs.require_editor"
    assert set(download["with"]) == {"artifact-ids", "merge-multiple", "path"}
    assert download["with"]["artifact-ids"] == "${{ steps.editor_input.outputs.archive_id }}"
    windows = owned["jobs"]["windows"]
    assert windows["if"] == "inputs.require_editor" and windows["needs"] == "linux"
    pins = [step["with"] for step in windows["steps"] if "actions/download-artifact@" in step.get("uses", "")]
    assert len(pins) == 4 and all(set(step) == {"artifact-ids", "merge-multiple", "path"} for step in pins)
    assert {step["artifact-ids"] for step in pins} == {
        "${{ fromJSON(inputs.editor_pin).origin.kit.id }}", "${{ steps.editor_input.outputs.archive_id }}",
        "${{ inputs.semantic_id }}", "${{ needs.linux.outputs.fixture_id }}"}
    uploads = [step["with"] for step in windows["steps"] if "actions/upload-artifact@" in step.get("uses", "")]
    assert len(uploads) == 1 and uploads[0]["path"] == "${{ runner.temp }}/owned-windows.json"


def test_invalid_ids_and_cross_attempt_or_cross_tree_producers_are_refused():
    current = dict(repository="example/owned", source="a" * 40, tree="b" * 40, run="81/2")
    transfer, kit, module, evidence = [binding.artifact(str(i), str(i) * 64) for i in range(1, 5)]
    origin = dict(context=current, kit=kit, module=module, evidence=evidence, vsix_sha256="c" * 64)
    pin = dict(origin=origin, bytes=100, sha256="d" * 64)
    for change in [dict(repository="other/owned"), dict(source="f" * 40), dict(tree="f" * 40),
                   dict(run="81/1"), dict(run="82/2")]:
        with refused():
            binding.expect(pin, {**current, **change}, transfer)
    for change in [dict(kit=module), dict(module=transfer), dict(evidence=kit),
                   dict(vsix_sha256="g" * 64), dict(fallback=True)]:
        with refused():
            binding.expect({**pin, "origin": {**origin, **change}}, current, transfer)
    for value in ("0", "01", "2,3", "", "latest", "123\n", 8):
        with refused():
            binding.artifact(value, "a" * 64)
    with refused():
        binding.decoded('{"source":"old","source":"new"}')
    with refused():
        binding.expect({**pin, "bytes": binding.ARCHIVE_LIMIT + 1}, current, transfer)


def test_archive_integrity_precedes_even_the_first_zip_read():
    raw = b"invalid archive"
    for size, sha in [(len(raw), "f" * 64), (len(raw) - 1, binding.digest(raw))]:
        with refused():
            binding.unpack(raw, dict(bytes=size, sha256=sha))


@pytest.mark.parametrize("case", ["extra", "escape", "link", "deflated", "origin", "size", "empty"])
def test_reject_unexpected_members_even_when_the_zip_digest_matches(case):
    data = BytesIO()
    with ZipFile(data, "w") as archive:
        for name in binding.LIMITS:
            info = ZipInfo(name)
            content = b"{}" if name == "origin.json" else b"data"
            if name == "workbench.wasm":
                if case == "escape":
                    info = ZipInfo("../workbench.wasm")
                if case == "link":
                    info.external_attr = (stat.S_IFLNK | 0o777) << 16
                if case == "deflated":
                    info.compress_type = ZIP_DEFLATED
                if case == "empty":
                    content = b""
            if name == "wasm-build.json" and case == "size":
                content = b" " * (binding.LIMITS[name] + 1)
            archive.writestr(info, content)
        if case == "extra":
            archive.writestr("extension.cjs", b"unexpected")
    raw = data.getvalue()
    origin = {"changed": True} if case == "origin" else {}
    with refused():
        binding.unpack(raw, dict(origin=origin, bytes=len(raw), sha256=binding.digest(raw)))


@pytest.mark.skipif(not os.getenv("RENTGEN_EDITOR_BINDING"), reason="Accepted same-run editor bytes required")
def test_real_editor_receipts_reject_rebound_modules_sources_and_incomplete_acceptance():
    receipt = binding.decoded(os.environ["RENTGEN_EDITOR_BINDING"])
    temp = Path(os.environ["RUNNER_TEMP"])
    origin = {key: receipt[key] for key in ("context", "kit", "module", "evidence", "vsix_sha256")}
    pin = dict(origin=origin, bytes=receipt["archive_bytes"], sha256=receipt["archive_sha256"])
    binding.expect(pin, binding.context(), receipt["transfer"])
    files = binding.unpack(binding.read(temp / "owned-editor-input/owned-editor.zip", binding.ARCHIVE_LIMIT), pin)
    linux = temp / "owned-wasm"
    proof = binding.decoded(binding.read(linux / "wasm-build.json", 8192))
    module = binding.read(linux / "workbench.wasm", 4 * binding.MIB)
    inventory = receipt["source_inventory_sha256"]
    accepted = binding.decoded(files["acceptance.json"])
    windows = binding.decoded(files["wasm-build.json"])
    installed = accepted["artifact_bindings"]

    def check(values):
        return binding.check_receipts(origin, values, proof, module, inventory)

    assert check(files)["windows_wasm_sha256"] == receipt["windows_wasm_sha256"]
    for change in [dict(source_commit="0" * 40), dict(trigger_head="0" * 40), dict(accepted=1),
                   dict(exact_source_and_installed_bytes_verified=False), dict(all_editor_process_trees_closed=False),
                   *(dict(artifact_bindings={**installed, key: "0" * 64}) for key in (
                       "vsix_sha256", "workbench_wasm_sha256", "source_inventory_sha256"))]:
        with refused():
            check({**files, "acceptance.json": binding.encoded({**accepted, **change})})
    for change in [dict(source_commit="0" * 40), dict(host=proof["host"]), dict(target="other"),
                   dict(input_sha256="0" * 64), dict(clean_builds=windows["clean_builds"][:1])]:
        with refused():
            check({**files, "wasm-build.json": binding.encoded({**windows, **change})})
    with refused():
        check({**files, "workbench.wasm": files["workbench.wasm"] + b"\0"})
