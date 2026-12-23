"""Compare normalized Go facts against independent full SQLite binding after every edit."""
from contextlib import closing
import hashlib
import json
from pathlib import Path
import runpy
import sqlite3
import subprocess
import sys
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from rentgen_core.graph import GraphBuildReceipt
from rentgen_core.manifests import CapturedInput
from rentgen_graph.build_store import BuildMode, _populate_store
from rentgen_graph.identity import identifier_key, source_key, source_metadata
from rentgen_graph.snapshot_adapter import _validate_outputs


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def scan(scanner, root):
    coverage = root.parent / "coverage.json"
    expected, texts = {}, {}
    for path in root.rglob("*.bsl"):
        key = path.relative_to(root).as_posix()
        layer, relative = key.split("/", 1)
        raw = path.read_bytes()
        expected[key] = CapturedInput(layer, relative, digest(raw), len(raw), "utf-8")
        texts[key] = raw.decode("utf-8-sig")
    records = subprocess.check_output(
        [scanner, "-mode", "callgraph-strict", "-coverage", coverage, root], timeout=20)
    raw, report = _validate_outputs(records, coverage.read_bytes(), expected, texts)
    return raw, report, [json.loads(line) for line in raw.splitlines()]


def facts(files, rows):
    """The example accepts only the controlled test vocabulary, never arbitrary source."""
    for file in files:
        path = file["source_path"]
        yield ["M", source_key(path), source_metadata(path, "")[2] or "", file["raw_sha256"]]
    for row in rows:
        key = source_key(row["source_path"])
        yield ["D", key, identifier_key(row["name"]), str(row["line"]), str(int(row["is_export"]))]
        for site in row["call_sites"]:
            parts = identifier_key(site["target"]).split(".")
            receiver = {"direct": "", "qualified": parts[0], "unresolved": "?"}[site["kind"]]
            yield ["C", key, f"{site['line']}:{site['column']}", receiver, parts[-1]]
    yield ["END"]


def reference(raw, report, files, rows):
    binding = GraphBuildReceipt("2", "source-path-v1", digest(report), digest(raw),
                                "fixture", "strict", "fixture", "0"*64, "static")
    with closing(sqlite3.connect(":memory:")) as db:
        _populate_store(db, 0, 0, mode=BuildMode.SNAPSHOT, binding=binding,
                        source_paths=tuple(f["source_path"] for f in files), _records=rows)
        return sorted(
            f"{source_key(a)}:{line}:{col}\t" + (reason or f"{source_key(t)}:{dest}")
            for a, line, col, reason, t, dest in db.execute("""
                SELECT a.source_path, s.line, s.column, s.reason, b.source_path, b.line
                FROM call_site s JOIN subroutine a ON s.caller_id=a.id
                LEFT JOIN subroutine b ON s.callee_id=b.id
            """))


def states(root):
    fixture = runpy.run_path(str(ROOT / "scripts/verification/editor_workbench/fixture.py"))
    fixture["write_sources"](root)
    caller = root / "base" / fixture["MODULE"]
    call = caller.read_bytes().replace(b"Value = 1;", b"WorkbenchProbe.Shared();\r\n    Local();")
    call += b"Procedure Local()\r\nEndProcedure\r\n"
    caller.write_bytes(call)
    common = "CommonModules/WorkbenchProbe/Ext/Module.bsl"
    base = root / "base" / common
    addon = root / "addon" / common
    addon.parent.mkdir(parents=True)
    data = base.read_bytes()
    local = source_key("base/" + fixture["MODULE"]) + ":6"
    target = "base/" + source_key(common)
    yield "initial", target + ":1"
    base.write_bytes(data.replace(b" Export", b""))
    yield "disable Export", "not_exported"
    base.write_bytes(data.replace(b"Shared", b"Renamed"))
    yield "rename method", "unknown_target"
    base.write_bytes(data + data)
    yield "duplicate method", "ambiguous_target"
    base.write_bytes(data)
    addon.write_bytes(data)
    yield "duplicate receiver", "ambiguous_receiver"
    base.unlink()
    yield "change layer", "addon/" + source_key(common) + ":1"
    addon.unlink()
    yield "delete", "unknown_receiver"
    base.write_bytes(b"// moved\r\n" + data)
    yield "restore", target + ":2"
    caller.write_bytes(call.replace(b"WorkbenchProbe.Shared();", b""))
    yield "remove qualified call", local
    base.unlink()
    yield "unreferenced target removed", local
    caller.write_bytes(call)
    yield "restore pending call", "unknown_receiver"
    base.write_bytes(data)
    yield "rebind", target + ":1"
    yield "unchanged", target + ":1"


def main(scanner, driver, runtime=None):
    if not __debug__ or not scanner.is_absolute() or not driver.is_absolute():
        raise SystemExit("Use assertions and absolute paths to bsl-scan and fixture")
    stream, cases, sources = [], [], []
    with TemporaryDirectory() as work:
        root = Path(work) / "src"
        for label, expected in states(root):
            raw, report, rows = scan(scanner, root)
            files = json.loads(report)["files"]
            stream.extend(facts(files, rows))
            if runtime:
                sources.append(json.dumps({f["source_path"]: (root / f["source_path"]).read_bytes().decode("utf-8")
                                           for f in files}))
            results = reference(raw, report, files, rows)
            assert any(x.endswith("\t" + expected) for x in results), (label, expected, results)
            cases.append(dict(name=label, sqlite=results))
    payload = "".join("\t".join(fields) + "\n" for fields in stream)
    out = subprocess.check_output([driver], input=payload, encoding="utf-8", timeout=20)
    i = -1
    for line in out.splitlines():
        if line.startswith("GEN\t"):
            i += 1
            _, version, n = line.split("\t")
            assert int(version) == i + 1
            cases[i].update(relinked=int(n), rust=[])
        else:
            assert i >= 0
            cases[i]["rust"].append(line)
    assert i + 1 == len(cases)
    for case in cases:
        assert sorted(case["rust"]) == case["sqlite"], case
    assert cases[-1]["relinked"] == 0
    if runtime:
        out = subprocess.check_output([runtime], input="\n".join(sources) + "\n", encoding="utf-8", timeout=20)
        for case, line in zip(cases, out.splitlines(), strict=True):
            case["rust_from_source"] = sorted(json.loads(line))
            assert case["rust_from_source"] == case["sqlite"], case
    print(json.dumps(cases, indent=2))


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
