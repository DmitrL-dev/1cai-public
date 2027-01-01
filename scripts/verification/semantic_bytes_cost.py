"""Pair two installed PyO3 query implementations on Linux in fresh processes.

CI pins A (control) and B (candidate) and checks the one changed Rust source.
The session supplies immutable synthetic bytes. Capture, permissions, database
I/O and CLI/MCP startup are outside the scope of this microbenchmark.
Wall time spans query() only. Both RSS samples are process high-water marks
including imports and inputs, in Linux KiB. No improvement is required.
"""

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
from statistics import median
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import perf_counter_ns


CONTROL = "5a35f797542fef35c39c2b302093683c837be1d9"
REFERENCE_SHA256 = "6790bc355c76ab814832c7c36079474935ac0cd87f64a21a61f8c07d57be15ca"
COPY_SHA256 = "f280639497b05a36f91bcdeed80677c0480fe639d46662a2571d7abe7d55973a"
BORROW_SHA256 = "0aac542eaee1f78fff4776219f196fae1bb945a5ee71e700a6ddb42fa374a328"
COPY_START = b"fn read(source: &mut impl Capture,"
BORROW_START = b"// Parse inside the reader's borrow."
REGISTRY = "/synthetic/registry"  # Scope input only. query() never opens it.
PROJECT = "d640f7c7-e3a9-4abf-8f69-e835b3ee1bfc"
SCOPE = hashlib.sha256(f"semantic-v1\0{REGISTRY}\0{PROJECT}".encode()).hexdigest()
OWNER = "base/Catalogs/A.xml"
FORM = "base/Catalogs/A/Forms/F/Ext/Form.xml"
MODULE = "base/Catalogs/A/Forms/F/Ext/Form/Module.bsl"
READS = {"cold": [FORM, MODULE], "warm": [], "update": [MODULE]}
ORDER = ["AB", "BA"] * 3
COLUMNS = ["before_wall_ns", "after_wall_ns", "before_peak_rss_kib", "after_peak_rss_kib",
           "before_prequery_peak_rss_kib", "after_prequery_peak_rss_kib"]


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def compact(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"))


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def reader_block(source, marker, digest):
    require(source.count(marker) == 1, "Ambiguous or missing reader")
    start = source.index(marker)
    stop = source.find(b"\n}\n", start)
    require(stop > start, "Unterminated reader")
    block = source[start:stop + 3]
    require(sha(block) == digest, "Review the new reader before measuring")
    return block


def copying_control(candidate, reader):
    """Keep all current contracts and call sites, change just the text reader."""
    require(sha(reader) == COPY_SHA256 and COPY_START not in candidate, "Unexpected copy reader")
    borrowed = reader_block(candidate, BORROW_START, BORROW_SHA256)
    header = borrowed.split(b"\n", 1)[1].split(b"    with_verified(", 1)[0]
    wrapper = reader + header + b"    inspect(&read(source, entry)?)\n}\n"
    return candidate.replace(borrowed, wrapper, 1)


def control(candidate, reference):
    require(sha(reference) == REFERENCE_SHA256, "Expected the pinned historical module")
    return copying_control(candidate, reader_block(reference, COPY_START, COPY_SHA256))


def inputs(updated):
    # Join small repeated blocks once, so setup never holds a second full copy.
    statements = (b'    Value = "' + b"x" * 1008 + b'";\n') * 64
    items = (b"<Item><Title>" + b"y" * 995 + b"</Title></Item>\n") * 64
    return {
        OWNER: b"<Catalog/>",
        FORM: b"".join([b"<Form>"] + [items] * 32
                       + [b"<Events><Event>Open</Event></Events></Form>"]),
        MODULE: b"".join([b"\n" if updated else b"", b"Procedure Prepare()\n"]
                         + [statements] * 64
                         + [b"EndProcedure\nProcedure Open()\nEndProcedure\n"]),
    }


class Session:
    def __init__(self, files):
        from rentgen_core.context import SnapshotRef
        from rentgen_core.sources import SourceEntry, SourceRef

        self.files = files
        self.hashes = {p: sha(data) for p, data in self.files.items()}
        manifest = [(p, self.hashes[p], len(self.files[p])) for p in sorted(self.files)]
        self.snapshot = sha(compact(manifest).encode())
        pin = SnapshotRef(PROJECT, self.snapshot, self.snapshot)
        self.rows = [SourceEntry(SourceRef(pin, *p.split("/", 1), h), size, "utf-8")
                     for p, h, size in manifest]
        self.reads = []
        self.events = []

    def entries(self):
        self.events.append("inventory")
        return self.rows

    def read_source(self, ref):
        require(self.events == ["authorize", "inventory"], "Read outside inventory lifetime")
        require(any(row.ref is ref for row in self.rows), "Unexpected source reference")
        path = f"{ref.layer_id}/{ref.relative_path}"
        self.reads.append(path)
        return self.files[path]

    def authorize(self):
        self.events.append("authorize")

    def checkpoint(self):
        self.events.append("checkpoint")

    def close(self):
        self.events.append("close")

    def arguments(self, cache):
        return ((REGISTRY, cache), (PROJECT, self.snapshot), ("handlers", None, None, 0),
                self, (self.close, self.authorize, lambda: False))

    def verify(self, phase, reply):
        publish = phase != "warm"
        require(self.events == ["authorize", "inventory", "checkpoint", "close"]
                + ["authorize"] * (1 + publish), "Unexpected session lifecycle")
        require(self.reads == READS[phase], "Incorrect source reuse")
        scanned = len(self.reads)
        row = {"kind": "handler", "name": "Open", "unresolved": None,
               "line": 4099 + int(self.files[MODULE].startswith(b"\n")),
               "path": FORM, "sha256": self.hashes[FORM],
               "owner": OWNER, "owner_sha256": self.hashes[OWNER],
               "module": MODULE, "module_sha256": self.hashes[MODULE]}
        counts = {"modules": 1, "definitions": 2, "sites": 0, "resolved": 0,
                  "dynamic": 0, "dispatch_kinds": {}, "named": 0, "candidates": 0,
                  "forms": 1, "handlers": 1, "linked": 1, "truncated_forms": 0, "unsupported": 0}
        expected = {"scope": SCOPE, "snapshot": self.snapshot, "profile": "bsl-lexical-forms-v1",
                    "counts": counts, "scanned": scanned, "reused": 2 - scanned,
                    "rows": [row], "next_offset": None}
        require(compact(json.loads(reply)) == compact(expected), "Unexpected handler result")
        return {"scanned": scanned, "reused": 2 - scanned,
                "read_bytes": sum(len(self.files[p]) for p in self.reads),
                "snapshot_sha256": self.snapshot, "reply_sha256": sha(reply.encode())}


def index_stamp(path):
    info = path.lstat()
    require(stat.S_ISREG(info.st_mode) and 102 < info.st_size <= 65536, "Unexpected index file")
    return info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns


def worker(module, digest, cache, phase):
    import resource

    from rentgen_core import local

    require(Path(local.__file__).resolve().is_relative_to(Path(sys.prefix).resolve()),
            "Expected the installed Core package")
    native = local._semantic_module(Path(module), digest)
    session = Session(inputs(phase == "update"))
    args = session.arguments(cache)
    before = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    start = perf_counter_ns()
    reply = native.query(*args)
    elapsed = perf_counter_ns() - start
    peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    require(elapsed > 0 and peak >= before > 0, "Missing time or RSS measurement")
    proof = session.verify(phase, reply)
    if phase == "update":
        # Excluded from both measurements. Exercise the newly written records
        # through the real decoder, including the changed handler coordinate.
        index = Path(cache) / (SCOPE + ".rgs")
        stamp = index_stamp(index)
        reopened = Session(session.files)
        reopened.verify("warm", native.query(*reopened.arguments(cache)))
        require(stamp == index_stamp(index), "Reopening changed the updated index")
        proof["reopened"] = True
    return {"proof": proof, "sample": [elapsed, peak, before]}


def stage(directory, path, digest):
    info = path.lstat()
    require(path.is_absolute() and stat.S_ISREG(info.st_mode)
            and 0 < info.st_size <= 32 * 1024**2 and re.fullmatch("[a-f0-9]{64}", digest),
            "Expected an absolute, pinned module")
    directory.mkdir(mode=0o700)
    module = directory / "_rentgen_semantic.so"
    shutil.copyfile(path, module)
    with module.open("rb") as stream:
        require(hashlib.file_digest(stream, "sha256").hexdigest() == digest, "Module hash mismatch")
    return module, digest


def measure(module, digest, cache, phase):
    index = cache / (SCOPE + ".rgs")
    if phase == "cold":
        cache.mkdir(mode=0o700)
    else:
        previous = index_stamp(index)
    result = subprocess.run(
        [sys.executable, "-I", "-B", "-X", f"pycache_prefix={module.parent}/unused-bytecode",
         str(Path(__file__).resolve()), "--worker", module, digest, cache, phase],
        cwd=module.parent, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, check=True, timeout=60,
    )
    report = json.loads(result.stdout)
    proof = report["proof"]
    current = index_stamp(index)
    if phase == "warm":
        require(previous == current, "Warm query rewrote the index")
    image = index.read_bytes()
    header = b"RGSEM\x01" + bytes.fromhex(SCOPE + proof["snapshot_sha256"])
    require(image.startswith(header) and hashlib.sha256(image[:-32]).digest() == image[-32:],
            "Index header or checksum mismatch")
    proof["index_sha256"] = sha(image)
    return proof, report["sample"]


def pairs(root, modules):
    phases = {}
    for i, order in enumerate(ORDER):
        # A private cold index per side and pair, reused only by that side.
        for phase in READS:
            samples = {}
            for side in order:
                proof, samples[side] = measure(*modules[side], root / f"{i}-{side}", phase)
                record = phases.setdefault(phase, {**proof, "samples": []})
                require(all(record[k] == v for k, v in proof.items()), "Result or index differs")
            record["samples"].append([value for pair in zip(samples["A"], samples["B"])
                                      for value in pair])
    for k in ("index_sha256", "snapshot_sha256"):
        require(phases["cold"][k] == phases["warm"][k] != phases["update"][k],
                "Incorrect index transition")
    for record in phases.values():
        record["median"] = dict(zip(COLUMNS, map(median, zip(*record["samples"])), strict=True))
    return phases


def main(source, before, before_sha, after, after_sha):
    require(re.fullmatch("[a-f0-9]{40}", source) and source == os.environ["GITHUB_SHA"]
            and before_sha != after_sha, "Expected the CI source and two different modules")
    with TemporaryDirectory(prefix="semantic-cost-", dir=os.environ["RUNNER_TEMP"]) as tmp:
        root = Path(tmp).resolve()
        modules = {"A": stage(root / "A", Path(before), before_sha),
                   "B": stage(root / "B", Path(after), after_sha)}
        return {"schema": "semantic-bytes-cost-v2", "source_commit": source,
                "reader_commit": CONTROL, "reader_source_sha256": REFERENCE_SHA256,
                "copy_reader_sha256": COPY_SHA256, "borrow_reader_sha256": BORROW_SHA256,
                "before_sha256": before_sha, "after_sha256": after_sha,
                "scope": "installed-pyo3-handlers-synthetic-memory", "abi": 1,
                "python": sys.version.split()[0], "platform": f"{sys.platform}-{os.uname().machine}",
                "pairs": len(ORDER), "order": ORDER, "columns": COLUMNS, "phases": pairs(root, modules)}


if __name__ == "__main__":
    require(sys.platform == "linux" and sys.implementation.name == "cpython"
            and sys.version_info[:2] == (3, 11) and sys.prefix != sys.base_prefix
            and sys.flags.isolated and sys.dont_write_bytecode, "Use the installed Linux venv with -I -B")
    if sys.argv[1:2] == ["--control"]:
        candidate, reference = sys.argv[2:]
        sys.stdout.buffer.write(control(Path(candidate).read_bytes(), Path(reference).read_bytes()))
    elif sys.argv[1:2] == ["--worker"]:
        print(compact(worker(*sys.argv[2:])))
    else:
        print(compact(main(*sys.argv[1:])))
