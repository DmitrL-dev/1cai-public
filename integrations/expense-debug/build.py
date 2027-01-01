"""Build a reproducible, platform-specific expense debugger VSIX offline."""
import argparse
import hashlib
from io import BytesIO
import json
from pathlib import Path
import re
import stat
from struct import unpack_from
import tomllib
from xml.sax.saxutils import escape, quoteattr
from zipfile import ZIP_STORED, ZipFile, ZipInfo


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
CORE = ROOT / "rust/posting-core"
MODULE = ROOT / "integrations/expense-bsl/ExpenseDemo/Forms/Check/Ext/Form/Module.bsl"
BINARIES = {"linux-x64": "rentgen-expense", "win32-x64": "rentgen-expense.exe"}


def _read(path, limit=4 * 1024**2):
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or not 0 < info.st_size <= limit:
        raise ValueError("Expected a regular, nonempty, bounded input file")
    with path.open("rb") as stream:
        data = stream.read(info.st_size + 1)
    if len(data) != info.st_size:
        raise ValueError("Input size changed while reading")
    return data


def _elf_x64(data):
    # The Linux CLI can be either ET_EXEC or a position-independent ET_DYN.
    if len(data) < 64 or data[:7] != b"\x7fELF\x02\x01\x01" or data[7] not in (0, 3):
        return False
    kind, machine, version, entry, table = unpack_from("<HHIQQ", data, 16)
    header, stride, count = unpack_from("<HHH", data, 52)
    if (kind not in (2, 3) or machine != 62 or version != 1 or not entry
            or header != 64 or stride != 56 or table < header or table + stride * count > len(data)):
        return False
    executable = False
    for i in range(count):
        tag, flags, offset, address, size, memory = unpack_from("<IIQQ8xQQ", data, table + i * stride)
        if tag == 1:  # PT_LOAD
            if size > memory or offset + size > len(data):
                return False
            if flags & 1 and address <= entry < address + size:
                executable = True
    return executable


def _pe_x64(data):
    if len(data) < 64 or data[:2] != b"MZ":
        return False
    pe, = unpack_from("<I", data, 60)
    if pe < 64 or pe + 24 > len(data):
        return False
    signature, machine, count, size, flags = unpack_from("<4sHH12xHH", data, pe)
    optional = pe + 24
    table = optional + size
    if (signature != b"PE\0\0" or machine != 0x8664 or (flags & 0x2002) != 2
            or size < 112 or table + 40 * count > len(data)):
        return False
    magic, entry, subsystem = unpack_from("<H14xI48xH", data, optional)
    if magic != 0x20B or subsystem != 3 or not entry:  # PE32+ console executable
        return False
    executable = False
    for i in range(count):
        virtual, address, raw, offset, flags = unpack_from("<IIII12xI", data, table + i * 40 + 8)
        if offset + raw > len(data):
            return False
        if flags & 0x20000000 and address <= entry < address + min(virtual, raw):
            executable = True
    return executable


def _check_notices(notices, license_bytes):
    # examples/notices.rs emits the repository license and one section per locked crate.
    lock = tomllib.loads(_read(CORE / "Cargo.lock").decode())
    expected = sorted(f"{p['name']} {p['version']}" for p in lock["package"] if "source" in p)
    parts = re.split(r"^--- ([A-Za-z0-9_-]+ \S+) ---\n", notices.decode(), flags=re.MULTILINE)
    if (parts[0] != license_bytes.decode() + "\n" or parts[1::2] != expected
            or any(not body.strip() for body in parts[2::2])):
        raise ValueError("NOTICES.txt differs from the expense CLI license inventory")


def _manifest(package, platform):
    if ((package["publisher"], package["name"], package["version"], package["main"])
            != ("rentgen", "expense-debug", "0.0.1", "./extension.cjs")
            or any(package.get(key) for key in (
                "dependencies", "devDependencies", "optionalDependencies", "peerDependencies",
                "extensionDependencies", "extensionPack", "browser",
            ))):
        raise ValueError("Expected the standalone rentgen.expense-debug extension")
    return f"""<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011">
<Metadata>
<Identity Language="ru-RU" Id={quoteattr(package['name'])} Version={quoteattr(package['version'])} Publisher={quoteattr(package['publisher'])} TargetPlatform={quoteattr(platform)}/>
<DisplayName>{escape(package['displayName'])}</DisplayName>
<Description xml:space="preserve">{escape(package['description'])}</Description>
<Categories>Debuggers</Categories>
<Properties>
<Property Id="Microsoft.VisualStudio.Code.Engine" Value={quoteattr(package['engines']['vscode'])}/>
<Property Id="Microsoft.VisualStudio.Code.ExtensionKind" Value={quoteattr(','.join(package['extensionKind']))}/>
<Property Id="Microsoft.VisualStudio.Code.ExecutesCode" Value="true"/>
</Properties><License>extension/LICENSE.txt</License>
</Metadata><Installation><InstallationTarget Id="Microsoft.VisualStudio.Code"/></Installation><Dependencies/>
<Assets>
<Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true"/>
<Asset Type="Microsoft.VisualStudio.Services.Content.Details" Path="extension/README.md" Addressable="true"/>
<Asset Type="Microsoft.VisualStudio.Services.Content.License" Path="extension/LICENSE.txt" Addressable="true"/>
</Assets></PackageManifest>
""".encode()


def _content_types(binaries):
    entries = "\n".join(f'<Override PartName="/{name}" ContentType="application/octet-stream"/>'
                        for name in binaries)
    return f"""<?xml version="1.0" encoding="utf-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="vsixmanifest" ContentType="text/xml"/>
<Default Extension="cjs" ContentType="application/javascript"/>
<Default Extension="json" ContentType="application/json"/>
<Default Extension="md" ContentType="text/markdown"/>
<Default Extension="txt" ContentType="text/plain"/>
{entries}
</Types>
""".encode()


def _executable(cli, platform, sha256):
    if platform not in BINARIES:
        raise ValueError("Unsupported target platform")
    data = _read(cli, 64 * 1024**2)
    digest = hashlib.sha256(data).hexdigest()
    if digest != sha256.lower():
        raise ValueError("CLI SHA-256 mismatch")
    check = _elf_x64 if platform == "linux-x64" else _pe_x64
    if not check(data):
        raise ValueError("CLI executable format does not match target platform")

    return data


def build_bytes(cli: Path, notices: Path, platform: str, sha256: str) -> bytes:
    data = _executable(cli, platform, sha256)
    return _archive(notices, platform, {"extension/bin/" + BINARIES[platform]: data},
                    hashlib.sha256(_read(MODULE)).hexdigest())


def build_saved_bytes(first: Path, second: Path, notices: Path, records: list[dict], *,
                      platform: str = "linux-x64", snapshot: Path | None = None) -> bytes:
    """Internal comparison. No arbitrary filenames or steps in the VSIX."""
    if platform not in BINARIES:
        raise ValueError("Unsupported target platform")
    origin = 1 if snapshot is None else 0
    if len(records) != 3 - origin or any(
        not isinstance(r, dict) or type(r.get("revision")) is not int or r["revision"] != i or
        any(not isinstance(r.get(k), str) or not re.fullmatch("[a-f0-9]{64}", r[k])
            for k in ("build_inputs_id", "executable_sha256", "source_sha256"))
        for i, r in enumerate(records, origin)
    ):
        raise ValueError("Expected two ordered saved builds" if origin else "Expected the snapshot and two saved builds")
    a, b = records[-2:]
    if (a["source_sha256"] != b["source_sha256"] or a["build_inputs_id"] == b["build_inputs_id"]
            or a["executable_sha256"] == b["executable_sha256"]):
        raise ValueError("Expected distinct builds of one source")
    binary = "extension/bin/" + BINARIES[platform]
    files = {binary: _executable(first, platform, a["executable_sha256"]),
             _second(platform): _executable(second, platform, b["executable_sha256"])}
    baseline = None
    if snapshot is not None:
        baseline = records[0]
        if (baseline["source_sha256"] != hashlib.sha256(_read(MODULE)).hexdigest()
                or baseline["source_sha256"] == a["source_sha256"]
                or any(len({r[key] for r in records}) != 3 for key in ("build_inputs_id", "executable_sha256"))):
            raise ValueError("Expected a distinct build of the original snapshot")
        files[_snapshot(platform)] = _executable(snapshot, platform, baseline["executable_sha256"])
    return _archive(notices, platform, files, a["source_sha256"],
                    (a["build_inputs_id"], b["build_inputs_id"]), baseline)


def _second(platform):
    name = "rentgen-expense-2.exe" if platform == "win32-x64" else "rentgen-expense-2"
    return "extension/bin/" + name


def _snapshot(platform):
    return "extension/bin/rentgen-expense-snapshot" + (".exe" if platform == "win32-x64" else "")


def _archive(notices, platform, binaries, source, saves=None, baseline=None):
    license_bytes = _read(ROOT / "LICENSE")
    notice_bytes = _read(notices)
    _check_notices(notice_bytes, license_bytes)
    package = _read(HERE / "package.json")
    scenario = _read(CORE / "fixtures/expense.json", 256 * 1024)
    binary = "extension/bin/" + BINARIES[platform]
    inputs = dict(schema=1, platform=platform, cli_sha256=hashlib.sha256(binaries[binary]).hexdigest(),
                  scenario_sha256=hashlib.sha256(scenario).hexdigest(),
                  source_sha256=source)
    if saves:
        inputs.update(schema=2, build_inputs_id=saves[0], second_build_inputs_id=saves[1],
                      second_cli_sha256=hashlib.sha256(binaries[_second(platform)]).hexdigest())
        doc = json.loads(package)
        doc["displayName"] = "Рентген. Два сохранения накладной"
        doc["description"] = "Учебная проверка двух сборок одного текста. Обе команды открывают шестой шаг."
        commands = [dict(command=f"rentgenExpense.debugSave{i}", category="Рентген",
                         title=f"Отладить накладную · сохранение {i}") for i in (1, 2)]
        if baseline is not None:
            inputs.update(schema=3, snapshot_build_inputs_id=baseline["build_inputs_id"],
                          snapshot_cli_sha256=hashlib.sha256(binaries[_snapshot(platform)]).hexdigest(),
                          snapshot_source_sha256=baseline["source_sha256"])
            doc["displayName"] = "Рентген. Снимок и два сохранения накладной"
            doc["description"] = "Откройте шаг 6 в исходном снимке или в одном из двух сохранений."
            commands.append(dict(command="rentgenExpense.debugSnapshot", category="Рентген",
                                 title="Отладить накладную · исходный снимок"))
        doc["activationEvents"] = ["onCommand:" + c["command"] for c in commands] + ["onDebug"]
        doc["contributes"]["commands"] = commands
        package = json.dumps(doc, ensure_ascii=False, separators=(",", ":")).encode()
    files = {
        "extension.vsixmanifest": _manifest(json.loads(package), platform),
        "[Content_Types].xml": _content_types(binaries),
        "extension/package.json": package,
        "extension/extension.cjs": _read(HERE / "extension.cjs"),
        "extension/README.md": _read(HERE / "README.md"),
        "extension/LICENSE.txt": license_bytes,
        "extension/NOTICES.txt": notice_bytes,
        "extension/inputs.json": json.dumps(inputs, separators=(",", ":")).encode(),
        "extension/data/expense.json": scenario,
        **binaries,
    }
    output = BytesIO()
    with ZipFile(output, "w", compression=ZIP_STORED) as archive:
        for name, content in sorted(files.items()):
            info = ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            info.create_system = 3
            info.external_attr = (0o100755 if name in binaries else 0o100644) << 16
            archive.writestr(info, content)
    return output.getvalue()


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--notices", type=Path, required=True)
    parser.add_argument("--platform", choices=BINARIES, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--sha256", required=True)
    args = parser.parse_args()
    content = build_bytes(args.cli, args.notices, args.platform, args.sha256)
    with args.output.open("xb") as stream:
        stream.write(content)
    print(json.dumps(dict(path=str(args.output.absolute()), size_bytes=len(content),
                          sha256=hashlib.sha256(content).hexdigest())))


if __name__ == "__main__":
    main()
