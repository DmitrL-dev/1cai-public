"""Static VSIX packaging checks. The expense workflow exercises the actual CLI."""
import hashlib
import importlib.util
from io import BytesIO
import json
from pathlib import Path
from struct import pack_into
import subprocess
import sys
import tomllib
from xml.etree import ElementTree
from zipfile import ZIP_STORED, ZipFile

import pytest


ROOT = Path(__file__).resolve().parents[2]
EXTENSION = ROOT / "integrations/expense-debug"
CORE = ROOT / "rust/posting-core"
MODULE = ROOT / "integrations/expense-bsl/ExpenseDemo/Forms/Check/Ext/Form/Module.bsl"
SPEC = importlib.util.spec_from_file_location("expense_debug_build", EXTENSION / "build.py")
builder = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(builder)


def digest(data):
    return hashlib.sha256(data).hexdigest()


# Synthetic headers model one executable segment. These bytes are never run.
def elf(machine=62, flags=5):
    data = bytearray(128)
    data[:7] = b"\x7fELF\x02\x01\x01"
    pack_into("<HHIQQ", data, 16, 3, machine, 1, 120, 64)
    pack_into("<HHH", data, 52, 64, 56, 1)
    pack_into("<IIQQQQQ", data, 64, 1, flags, 0, 0, 0, 128, 128)
    return bytes(data)


def pe(machine=0x8664, flags=0x22):
    data = bytearray(1024)
    data[:2] = b"MZ"
    pack_into("<I", data, 60, 128)
    pack_into("<4sHH12xHH", data, 128, b"PE\0\0", machine, 1, 240, flags)
    pack_into("<H", data, 152, 0x20B)
    pack_into("<I", data, 152 + 16, 0x1000)
    pack_into("<H", data, 152 + 68, 3)
    pack_into("<IIII12xI", data, 152 + 240 + 8, 16, 0x1000, 512, 512, 0x60000020)
    return bytes(data)


@pytest.fixture
def notices(tmp_path):
    lock = tomllib.loads((CORE / "Cargo.lock").read_text("utf-8"))
    versions = sorted((p["name"], p["version"]) for p in lock["package"] if "source" in p)
    sections = "".join(f"\n--- {name} {version} ---\n\n[LICENSE]\nTest notice\n"
                       for name, version in versions)
    path = tmp_path / "NOTICES.txt"
    path.write_bytes((ROOT / "LICENSE").read_bytes() + sections.encode())
    return path


@pytest.mark.parametrize("platform,leaf,data", [
    ("linux-x64", "rentgen-expense", elf()),
    ("win32-x64", "rentgen-expense.exe", pe()),
], ids=["linux", "windows"])
def test_reproducible_platform_vsix_contains_exact_inputs(tmp_path, notices, platform, leaf, data):
    cli = tmp_path / "input"
    cli.write_bytes(data)
    first = builder.build_bytes(cli, notices, platform, digest(data))
    renamed = cli.rename(tmp_path / "другой файл")
    assert first == builder.build_bytes(renamed, notices, platform, digest(data).upper())

    binary = "extension/bin/" + leaf
    scenario = (CORE / "fixtures/expense.json").read_bytes()
    files = {
        **{"extension/" + name: (EXTENSION / name).read_bytes()
           for name in ("package.json", "README.md", "extension.cjs")},
        "extension/LICENSE.txt": (ROOT / "LICENSE").read_bytes(),
        "extension/NOTICES.txt": notices.read_bytes(),
        "extension/data/expense.json": scenario,
        binary: data,
    }
    with ZipFile(BytesIO(first)) as archive:
        assert archive.namelist() == sorted([
            *files, "extension.vsixmanifest", "[Content_Types].xml", "extension/inputs.json",
        ])
        assert {name: archive.read(name) for name in files} == files
        for info in archive.infolist():
            assert info.create_system == 3 and info.compress_type == ZIP_STORED
            assert info.external_attr >> 16 == (0o100755 if info.filename == binary else 0o100644)
        inputs = json.loads(archive.read("extension/inputs.json"))
        assert type(inputs["schema"]) is int
        assert inputs == dict(schema=1, platform=platform, cli_sha256=digest(data),
                              scenario_sha256=digest(scenario), source_sha256=digest(MODULE.read_bytes()))
        manifest = ElementTree.fromstring(archive.read("extension.vsixmanifest"))
        identity = manifest.find(".//{*}Identity")
        assert identity.get("TargetPlatform") == platform
        assert identity.get("Publisher") == "rentgen" and identity.get("Id") == "expense-debug"
        assert identity.get("Version") == "0.0.1"
        assert {asset.get("Path") for asset in manifest.findall(".//{*}Asset")} == {
            "extension/package.json", "extension/README.md", "extension/LICENSE.txt",
        }
        types = ElementTree.fromstring(archive.read("[Content_Types].xml"))
        assert types.find("{*}Override").get("PartName") == "/" + binary


@pytest.mark.parametrize("platform,data", [
    ("linux-x64", pe()), ("linux-x64", b"\x7fELF"), ("linux-x64", elf()[:-1]),
    ("linux-x64", elf(machine=183)), ("linux-x64", elf(flags=4)),
    ("win32-x64", elf()), ("win32-x64", b"MZ" + b"\xff" * 64), ("win32-x64", pe()[:-1]),
    ("win32-x64", pe(machine=0xAA64)), ("win32-x64", pe(flags=0x2022)),
], ids=["pe-on-linux", "elf-magic-only", "elf-truncated", "elf-arm", "elf-no-exec",
        "elf-on-windows", "pe-bad-offset", "pe-truncated", "pe-arm", "pe-dll"])
def test_correct_pin_cannot_override_format_or_platform(tmp_path, notices, platform, data):
    cli = tmp_path / "input"
    cli.write_bytes(data)
    with pytest.raises(ValueError, match="executable format"):
        builder.build_bytes(cli, notices, platform, digest(data))


def test_reject_foreign_pins_notices_and_targets(tmp_path, notices):
    cli = tmp_path / "input"
    cli.write_bytes(elf())
    pin = digest(elf())
    with pytest.raises(ValueError, match="SHA-256"):
        builder.build_bytes(cli, notices, "linux-x64", digest(pe()))
    with pytest.raises(ValueError, match="platform"):
        builder.build_bytes(cli, notices, "darwin-x64", pin)
    with pytest.raises(ValueError, match="regular"):
        builder.build_bytes(tmp_path, notices, "linux-x64", pin)
    notices.write_bytes(notices.read_bytes().rsplit(b"\n--- ", 1)[0])
    with pytest.raises(ValueError, match="NOTICES"):
        builder.build_bytes(cli, notices, "linux-x64", pin)


@pytest.mark.parametrize("platform, suffix, payload_bytes, other_bytes", [
    ("linux-x64", "", elf(), pe()), ("win32-x64", ".exe", pe(), elf()),
], ids=["linux", "windows"])
def test_two_saves_are_ordered_distinct_and_keep_one_source(tmp_path, notices, platform, suffix,
                                                           payload_bytes, other_bytes):
    paths = [tmp_path / "one", tmp_path / "two"]
    records = []
    for i, path in enumerate(paths, 1):
        payload = payload_bytes + bytes([i])
        path.write_bytes(payload)
        records.append(dict(revision=i, build_inputs_id=digest(bytes([i])),
                            executable_sha256=digest(payload), source_sha256=digest(b"same")))
    def build(first, second, notices, records):
        return builder.build_saved_bytes(first, second, notices, records, platform=platform)

    one, two = records
    raw = build(*paths, notices, records)
    assert raw == build(*paths, notices, records)
    if platform == "linux-x64":
        assert raw == builder.build_saved_bytes(*paths, notices, records)
    with pytest.raises(ValueError, match="Unsupported target"):
        builder.build_saved_bytes(*paths, notices, records, platform="win32-arm64")
    names = ["extension/bin/rentgen-expense" + suffix, "extension/bin/rentgen-expense-2" + suffix]
    with ZipFile(BytesIO(raw)) as reader:
        assert len(reader.infolist()) == 11
        assert sorted(i.filename for i in reader.infolist() if i.external_attr >> 16 == 0o100755) == sorted(names)
        assert [reader.read(n) for n in names] == [p.read_bytes() for p in paths]
        types = ElementTree.fromstring(reader.read("[Content_Types].xml"))
        assert [x.get("PartName") for x in types.findall("{*}Override")] == ["/" + n for n in names]
        package = json.loads(reader.read("extension/package.json"))
        commands = ["rentgenExpense.debugSave1", "rentgenExpense.debugSave2"]
        assert [c["command"] for c in package["contributes"]["commands"]] == commands
        assert package["activationEvents"] == ["onCommand:" + c for c in commands] + ["onDebug"]
        assert json.loads(reader.read("extension/inputs.json")) == dict(
            schema=2, platform=platform, cli_sha256=one["executable_sha256"],
            second_cli_sha256=two["executable_sha256"], source_sha256=digest(b"same"),
            build_inputs_id=one["build_inputs_id"], second_build_inputs_id=two["build_inputs_id"],
            scenario_sha256=digest((CORE / "fixtures/expense.json").read_bytes()))
    snapshot = tmp_path / "snapshot"
    snapshot.write_bytes(payload_bytes + bytes([0]))
    baseline = dict(revision=0, build_inputs_id=digest(bytes([0])), executable_sha256=digest(snapshot.read_bytes()),
                    source_sha256=digest(builder.MODULE.read_bytes()))

    def history(rows):
        return builder.build_saved_bytes(*paths, notices, rows, snapshot=snapshot, platform=platform)

    triple = [baseline, one, two]
    data = history(triple)
    assert data == history(triple)
    with ZipFile(BytesIO(data)) as reader:
        assert len(reader.infolist()) == 12
        original = "extension/bin/rentgen-expense-snapshot" + suffix
        assert sorted(i.filename for i in reader.infolist() if i.external_attr >> 16 == 0o100755) == sorted(names + [original])
        assert reader.read(original) == snapshot.read_bytes()
        assert [reader.read(n) for n in names] == [p.read_bytes() for p in paths]
        types = ElementTree.fromstring(reader.read("[Content_Types].xml"))
        assert [x.get("PartName") for x in types.findall("{*}Override")] == ["/" + n for n in names + [original]]
        package = json.loads(reader.read("extension/package.json"))
        history_ids = commands + ["rentgenExpense.debugSnapshot"]
        assert [c["command"] for c in package["contributes"]["commands"]] == history_ids
        assert package["activationEvents"] == ["onCommand:" + c for c in history_ids] + ["onDebug"]
        with ZipFile(BytesIO(raw)) as pair:
            pins = json.loads(pair.read("extension/inputs.json"))
        assert json.loads(reader.read("extension/inputs.json")) == dict(
            pins, schema=3, snapshot_source_sha256=baseline["source_sha256"],
            snapshot_build_inputs_id=baseline["build_inputs_id"], snapshot_cli_sha256=baseline["executable_sha256"])
    with pytest.raises(ValueError):
        build(*paths, notices, triple)
    for wrong in [records, [one, baseline, two], [baseline, two, one],
                  [dict(baseline, revision=False), one, two], [dict(baseline, source_sha256=digest(b"alien")), one, two],
                  [dict(baseline, build_inputs_id=two["build_inputs_id"]), one, two],
                  [dict(baseline, executable_sha256=one["executable_sha256"]), one, two],
                  [baseline, *(dict(r, source_sha256=baseline["source_sha256"]) for r in records)]]:
        with pytest.raises(ValueError):
            history(wrong)
    snapshot.write_bytes(other_bytes)
    with pytest.raises(ValueError, match="SHA-256"):
        history(triple)
    with pytest.raises(ValueError, match="executable format"):
        history([dict(baseline, executable_sha256=digest(other_bytes)), one, two])

    for bad in [[], [one], [two, one], [dict(one, revision=True), two],
                [one, dict(two, build_inputs_id=one["build_inputs_id"])],
                [one, dict(two, executable_sha256=one["executable_sha256"])],
                [one, dict(two, build_inputs_id="F" * 64)], [one, dict(two, source_sha256=digest(b"other"))]]:
        with pytest.raises(ValueError):
            build(*paths, notices, bad)
    with pytest.raises(ValueError, match="SHA-256"):
        build(*reversed(paths), notices, records)
    paths[1].write_bytes(other_bytes)
    with pytest.raises(ValueError, match="executable format"):
        build(*paths, notices, [one, dict(two, executable_sha256=digest(other_bytes))])


def test_command_writes_only_a_new_verified_output(tmp_path, notices):
    cli = tmp_path / "cli"
    cli.write_bytes(elf())
    output = tmp_path / "demo.vsix"
    command = [sys.executable, "-I", "-B", EXTENSION / "build.py", "--cli", cli,
               "--notices", notices, "--platform", "linux-x64", "--output", output, "--sha256"]
    assert subprocess.run([*command, "invalid"], capture_output=True).returncode != 0
    assert not output.exists()
    command.append(digest(elf()))
    receipt = json.loads(subprocess.run(command, check=True, capture_output=True).stdout)
    raw = builder.build_bytes(cli, notices, "linux-x64", digest(elf()))
    assert output.read_bytes() == raw
    assert receipt == dict(path=str(output.absolute()), size_bytes=len(raw), sha256=digest(raw))
    output.write_bytes(b"existing")
    assert subprocess.run(command, capture_output=True).returncode != 0
    assert output.read_bytes() == b"existing"
