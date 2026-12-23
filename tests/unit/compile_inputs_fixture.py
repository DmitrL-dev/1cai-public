"""Owned compile records for read-only contract tests. No 1C process or database."""
from dataclasses import asdict
from uuid import uuid4

from rentgen_core.manifests import canonical_bytes, sha256
from rentgen_core.metadata_apply_gate import STEPS
from rentgen_core.native_platform import CONTEXTS


EXE_HASH = "d" * 64
CONFIG = b"""<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses">
<Configuration uuid="7e924aed-6a9a-4fe5-a304-00056b8bb940">
<Properties><Name>Fixture</Name></Properties></Configuration></MetaDataObject>"""


def inventory(folder, *, authorize):
    authorize()
    rows = []
    for file in folder.rglob("*"):
        if file.is_file():
            raw = file.read_bytes()
            rows.append(dict(path=file.relative_to(folder).as_posix(), size=len(raw), sha256=sha256(raw)))
    return sorted(rows, key=lambda row: row["path"])


def seal(path, report):
    report.pop("report_sha256", None)
    report["report_sha256"] = sha256(canonical_bytes(report))
    path.write_bytes(canonical_bytes(report))


def record(root, principal, receipt, files, replacement, *, diagnostics=False):
    from rentgen_core.native_resources import DiskLimits, admission_record

    run = root / "platform-checks" / str(uuid4())
    run.mkdir(parents=True)
    ref = receipt["source_ref"]
    target = ref["relative_path"]
    header = dict(schema=1, run_id=run.name)
    subject = dict(proposal_content_id=receipt["proposal_content_id"], source_ref=ref,
                   platform_executable_sha256=EXE_HASH)
    request = dict(**header, project_id=receipt["project_id"], requested_by=asdict(principal),
                   input=dict(**subject, profile="native-compile-v1",
                              platform_executable=str(root / "absent" / "1cv8.exe")),
                   execution_policy="native-resources-v1", admission=admission_record(DiskLimits()),
                   created_at="2026-12-01T00:00:00+00:00")
    (run / "request.json").write_bytes(canonical_bytes(request))
    analysis = dict(steps=[], contexts=list(CONTEXTS))
    report = dict(**header, **subject, candidate_sha256=sha256(replacement),
                  evidence="local_unattested", runtime_dependencies="not_fully_pinned",
                  tests={"status": "not_run"}, apply={"status": "unavailable"}, analysis=analysis)
    for step in STEPS:
        data = dict(name=step, exit_code=101 if step == "candidate-check" and diagnostics else 0,
                    elapsed_ms=10, log="private fixture log")
        for channel in ("log", "stdout", "stderr"):
            raw = data["log"].encode() if channel == "log" else b"test only"
            (run / (step+"."+channel)).write_bytes(raw)
            data[channel+"_sha256"] = sha256(raw)
        analysis["steps"].append(data)
    for phase in ("baseline", "candidate"):
        entries = files if phase == "baseline" else files | {target: replacement}
        for path, raw in entries.items():
            output = run / phase / path
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_bytes(raw)
        rows = inventory(run / phase, authorize=lambda: None)
        report[phase+"_input_sha256"] = sha256(canonical_bytes(rows))
        native = entries[target].decode("utf-8-sig").replace("\r\n", "\n").encode("utf-8-sig")
        exported = run / (phase + "-roundtrip") / target
        exported.parent.mkdir(parents=True)
        exported.write_bytes(native)
        analysis[phase] = dict(status="diagnostics_present" if phase == "candidate" and diagnostics else "passed",
                               native_module_sha256=sha256(native), module_text_verified=True)
    seal(run / "report.json", report)
    return run
