"""Keep the active product labels separate from external platform identifiers."""
from html import unescape
from io import BytesIO
import json
from pathlib import Path
import re
from runpy import run_path
from unittest import skipUnless
from xml.etree import ElementTree
from zipfile import ZipFile


ROOT = Path(__file__).resolve().parents[2]
SURFACES = (
    "README.md", "ROADMAP.md", "GETTING_STARTED.md", "docs/README.md",
    "integrations/vscode-rentgen/README.md", "integrations/open-editor/README.md",
    "integrations/expense-debug/README.md", "integrations/expense-debug/package.json",
    "integrations/expense-debug/build.py", "integrations/expense-debug/extension.cjs",
    "integrations/expense-bsl/README.md", "rust/posting-core/README.md",
    "pyproject.toml", "packaging/core/README.md", "packaging/fixtures/*/README.md",
    "scripts/release/README.md", "scripts/verification/export_core_kit.py",
    "scripts/release/prepare_experimental_linux.py", "scripts/release/prepare_owned_linux.py",
    "scripts/release/EXPERIMENTAL-LINUX.md", "scripts/release/OWNED-LINUX-KIT.md",
    "scripts/release/RELEASE-PLAN-CONTRACT.md",
    "docs/assets/*.svg", "site/*.html", "site/site.js", "site/assets/*.svg",
    "rentgen_core/**/*.py", "rentgen_graph/**/*.py", "rentgen_diagnostics/**/*.py",
    "go/**/*.go", "scripts/verification/verify_native_platform.py",
    "rentgen_core/gui_assets/*.html", "rentgen_core/gui_assets/*.js",
    "integrations/vscode-rentgen/package.json", "integrations/vscode-rentgen/build.py",
    "integrations/vscode-rentgen/extension.cjs", "integrations/vscode-rentgen/lib/*.cjs",
    "integrations/open-editor/prepare.py", "integrations/open-editor/repair_model.py",
    "integrations/open-editor/run_repair.py", "integrations/open-editor/repair_workflow.py",
    "rust/posting-core/Cargo.toml", "rust/posting-core/src/**/*.rs",
    "ARCHITECTURE.md", "CONTRIBUTING.md", "docs/CAPABILITIES.md", "docs/USER_GUIDE.md",
    "docs/START_HERE.md", "docs/product/PRODUCT.md", "docs/product/FULL-FINAL-PLAN.md",
    "docs/product/WORKBENCH.md", "docs/product/BACKLOG.md", "docs/product/CONTINUATION.md",
    "docs/product/INDEX-MEASUREMENTS.md", "docs/product/PLATFORM-RESEARCH.md",
    "docs/product/DRAFT-EDITOR.md", "docs/product/DRAFT-HISTORY-DESIGN.md",
    "docs/product/METADATA-LIVE-APPLY.md", "docs/product/WORKFLOW-STATE-ADR.md",
    "docs/product/SOURCE-DISCOVERY.md", "docs/product/SNAPSHOT-PUBLICATION-ADR.md",
    "scripts/verification/verify_observer_delivery.py", "scripts/verification/verify_snapshot_diff_delivery.py",
    "scripts/verification/verify_linux_capture_delivery.py", "scripts/verification/publication_overlap_probe.py",
    "scripts/verification/verify_owned_linux_delivery.py", "scripts/verification/owned_linux_sdk_probe.py",
    "scripts/verification/verify_metadata_migration.py",
    "scripts/verification/editor_workbench/fixture.py", "scripts/verification/editor_workbench/README.md",
    "rust/posting-core/TRANSFER.md", "rust/input-core/PROTOCOL.md", "rust/workbench-runtime/SEMANTIC.md",
    "docs/product/INDEPENDENT-RUNTIME.md", "docs/product/PLATFORM-ACCEPTANCE.md",
    "docs/product/IDE-DEVELOPMENT-PLAN.md", "docs/product/BREAKPOINTS.md",
    "docs/product/EDT-COMMAND-BOUNDARY.md", "docs/product/EDT-METADATA-DESIGN.md",
    "docs/product/CI-OPTIMIZATION-GUARD.md", "docs/product/DAILY-DEVELOPMENT-ACCEPTANCE.md",
    "docs/product/DRAFT-MCP.md", "docs/product/EDITOR-DIAGNOSTIC-ATTEMPT.md",
    "docs/product/EDITOR-REPAIR-ACCEPTANCE.md", "docs/product/EDITOR-REPAIR-DESIGN.md",
    "docs/product/EDT-EXECUTION.md", "docs/product/EDT-METADATA-EXPERIMENT.md",
    "docs/product/LARGE-DRAFT-MCP.md", "docs/product/LOCAL-AGENT-PERFORMANCE.md",
    "docs/product/MANUAL-DRAFT-EDIT.md", "docs/product/MCP-ARGUMENT-FEEDBACK.md",
    "docs/product/METADATA-MIGRATION.md", "docs/product/METADATA-NATIVE-BUSINESS.md",
    "docs/product/METADATA-PREVIEW.md", "docs/product/NATIVE-RESOURCES.md",
    "docs/product/PROJECT-DRAFTS-HTTP.md", "docs/product/RUNTIME-DIRECTORY-STAMPS.md",
    "docs/product/SOURCE-FACTS-REVIEW.md", "docs/verification/debug-process-birth.md",
    "docs/product/OPEN-EDITOR-ACCEPTANCE.md", "docs/product/LOCAL-REPAIR.md",
    "docs/product/PROPOSAL-LIVE-APPLY.md", "site/styles.css", "rust/*/README.md",
    "docs/product/READINESS.md", "docs/product/DIAGNOSTIC-KERNEL.md",
    "rust/diagnostic-core/*.md", ".github/pull_request_template.md", "requirements-rentgen.txt",
    "rust/posting-core/web/*.html", "rust/posting-core/web/*.js", "rust/posting-core/web/*.css",
    "rust/posting-core/examples/*.rs",
    "integrations/expense-bsl/ExpenseDemo/**/*.xml", "integrations/expense-bsl/ExpenseDemo/**/*.bsl",
)
LINK = re.compile(r"""https?://[^\s<>"']+|\b(?:href|src|srcset)\s*=\s*(?:"[^"]*"|'[^']*')""", re.I)
PLATFORM = re.compile(r"(?:\b|(?<=[а-яё])|(?<=\blive)|(?<=\bnative))1[C\u0421](?:ai|аи|enterprise)?(?:\b|(?=[а-яё]))", re.I)
# Preserve historical evidence locations and previously published deep links.
LEGACY_PATH = re.compile(
    r"`C:/1cAI/output/product-readiness-2026-09-08(?:/(?:open-codium-qwen4b|open-editor-acceptance)\.json)?`"
)
LEGACY_ANCHOR = re.compile(
    r'^<a name="installed-dev(?:9-and-native-1c-check|1[01]-follow-up-on-native-1c)"></a>$'
)
# Keep the existing GitHub repository name and module import paths resolvable.
TECHNICAL_NAME = re.compile(r"\b1cai(?:-public\b|/bsl-scan(?=/|\b))")
LOCAL_TARGET = re.compile(r"\]\((?:[\w.-]+/)*[\w.-]+\.md#[\w-]+\)")
# Exact producer and consumer values in existing machine-readable receipts.
DIFF_LIMIT = '"Actual synthetic fixture only; no minimum-platform, native 1C/EDT or model qualification.",'
WIRE_VALUES = {
    "rentgen_core/metadata_runs.py": 'evidence["source"] == "real 1C/YAxUnit on a new owned file infobase",',
    "scripts/verification/verify_metadata_migration.py": '"source": "real 1C/YAxUnit on a new owned file infobase",',
    "scripts/verification/owned_linux_sdk_probe.py": DIFF_LIMIT,
    "scripts/verification/verify_owned_linux_delivery.py": DIFF_LIMIT,
}


def _has_platform_name(line):
    visible = LOCAL_TARGET.sub("]", LEGACY_PATH.sub(" ", LEGACY_ANCHOR.sub(" ", unescape(line))))
    return PLATFORM.search(TECHNICAL_NAME.sub(" ", LINK.sub(" ", visible))) is not None


def test_product_name_boundaries():
    assert _has_platform_name("<title>Рентген для 1С</title>")
    assert _has_platform_name('content="1C:Enterprise"')
    assert _has_platform_name("Rentgen for 1CEnterprise")
    assert _has_platform_name(json.loads(r'"Check draft with 1\u0043"'))
    assert _has_platform_name('<a href="/1c/">1&#x421;</a>')
    assert _has_platform_name('[1С](GUIDE.md#native-1c)')
    assert _has_platform_name("fast parallel BSL code scanner for 1cAI.")
    assert _has_platform_name('content: "1СAI"')
    assert _has_platform_name("пакет 1САИ")
    assert _has_platform_name("тесты1С и применение")
    assert _has_platform_name("No live1C apply")
    assert _has_platform_name("native1С")
    assert not _has_platform_name("digest 7c74add1051c")
    assert _has_platform_name("1Спродукт")
    assert _has_platform_name("Пример 1С в `C:/1cAI/output/product-readiness-2026-09-08`")
    assert not _has_platform_name("Записи в `C:/1cAI/output/product-readiness-2026-09-08`")
    assert not _has_platform_name('<a name="installed-dev9-and-native-1c-check"></a>')
    assert not _has_platform_name('import "1cai/bsl-scan/internal/scanner"')
    assert not _has_platform_name('[Платформа](GUIDE.md#native-1c)')
    assert not _has_platform_name('1cv8.exe /1cai-public/ href="/1c/" xmlns="http://v8.1c.ru/8.3/MDClasses"')


# The dev20 / 0.1.21 candidates already refer to source 2a30f48. Keep this
# snapshot fixed so even a newly filled gap in the version series is checked.
RECORDED_RELEASES = {
    "core": {f"0.1.0.dev{n}" for n in (7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 19, 20)},
    "companion": {f"0.1.{n}" for n in (4, 8, 9, 10, 11, 12, 13, 14, 15, 17, 18, 20, 21)},
}
# Preserve link labels and the prose around code spans and named dependencies.
NOTE_MARKUP = re.compile(
    r"(?<!`)(`+)(?!`).*?(?<!`)\1(?!`)|(?<=\])(?:\([^)]*\)|\[[^\]]*\])|^ {0,3}\[[^\]]+\]:\s*\S+"
)
EXTERNAL_NAMES = re.compile(
    r"\b(?:1[C\u0421]:(?:Напарник|EDT)|SonarQube 1C BSL Community plugin|"
    r"1c-(?:meta|syntax|company)|vscode-1c-platform-tools)\b", re.I
)


def _release_note_violations(releases):
    for component, recorded in RECORDED_RELEASES.items():
        for path in sorted((releases / component).glob("*/RELEASE_NOTES.md")):
            if path.parent.name in recorded:
                continue
            fence = None
            for number, line in enumerate(path.read_text("utf-8-sig").splitlines(), 1):
                if fence:
                    if re.fullmatch(fence + fence[0] + "*", line.strip()):
                        fence = None
                    continue
                opening = re.match(r" {0,3}(`{3,}(?=[^`]*$)|~{3,})", line)
                if opening:
                    fence = opening[1]
                    continue
                visible = EXTERNAL_NAMES.sub(" ", NOTE_MARKUP.sub(" ", line))
                if _has_platform_name(visible):
                    yield f"{path.relative_to(releases).as_posix()}:{number}"


def test_release_note_boundaries(tmp_path):
    notes = {
        "core/0.1.0.dev20": "1С",
        "companion/0.1.21": "1C",
        "core/0.1.0.dev21": (
            "```powershell\nGet-Item C:/1c/\n```\n"
            "`1С`, 1cv8.exe, 1cai-public, [EDT](../1c/docs.md), 1С:Напарник\n"
            "[Рентген для 1С](https://example.org/1c/)\n"
        ),
        "companion/0.1.22": (
            "~~~\n1C\n~~~\n[SonarQube 1C BSL Community plugin][1c]\n[1c]: ../1c/docs.md\n"
            "1C:EDT MCP и Rentgen for 1C"
        ),
        "core/0.1.0.dev18": "## Пакет 1САИ",
    }
    for directory, text in notes.items():
        (tmp_path / directory).mkdir(parents=True)
        (tmp_path / directory / "RELEASE_NOTES.md").write_text(text, encoding="utf-8")
    assert list(_release_note_violations(tmp_path)) == [
        "core/0.1.0.dev18/RELEASE_NOTES.md:1",
        "core/0.1.0.dev21/RELEASE_NOTES.md:5",
        "companion/0.1.22/RELEASE_NOTES.md:6",
    ]


def test_new_release_notes():
    violations = list(_release_note_violations(ROOT / "releases"))
    assert not violations, violations


def _companion_labels(archive):
    # Read the rendered gallery fields and decoded strings seen by VS Code.
    # Command IDs, license notices and administrator-supplied profile names
    # are not labels authored by the extension.
    manifest = ElementTree.fromstring(archive.read("extension.vsixmanifest"))
    for field in ("DisplayName", "Description", "Tags", "Categories"):
        element = manifest.find(f"{{*}}Metadata/{{*}}{field}")
        assert element is not None, field
        yield f"extension.vsixmanifest:{field}", "".join(element.itertext())

    package = json.loads(archive.read("extension/package.json"))
    for field in ("displayName", "description"):
        yield f"package.json:{field}", package[field]
    for feature, options in package["capabilities"].items():
        if "description" in options:
            yield feature, options["description"]
    ui = package["contributes"]
    for command in ui["commands"]:
        for field in ("title", "shortTitle", "category"):
            if field in command:
                yield f"{command['command']}:{field}", command[field]
    for views in ui["views"].values():
        for view in views:
            yield view["id"], view["name"]
    for welcome in ui["viewsWelcome"]:
        yield f"{welcome['view']}:welcome", welcome["contents"]
    for name in archive.namelist():
        if re.fullmatch(r"extension/package\.nls(?:\.[\w-]+)?\.json", name):
            for key, text in json.loads(archive.read(name)).items():
                yield f"{name}:{key}", text


@skipUnless((ROOT / ".git").exists(), "Requires the full source checkout")
def test_companion_vsix_labels():
    build = run_path(str(ROOT / "integrations/vscode-rentgen/build.py"))
    with ZipFile(BytesIO(build["build_bytes"]())) as archive:
        violations = [field for field, text in _companion_labels(archive) if _has_platform_name(text)]
    assert not violations, violations


# Dated session evidence, release records and a comparison naming third-party
# products. Keep these exact pages as history. A date or version in a new
# filename does not exempt it from the naming check.
HISTORICAL_PAGES = {
    "AUDIT-20260912.md",
    "COMPETITOR-MATRIX.md",
    "DEV15-LOCAL-CANDIDATE-20260928.md",
    "DEV15-RELEASE-QUALIFICATION-20260928.md",
    "EDITOR-NATIVE-DEV14-20260927.md",
    "EDITOR-RUNTIME-PIN-DEV11.md",
    "EDT-LIVE-NATIVE-DEV10.md",
    "EDT-LIVE-NATIVE-DEV13-20260927.md",
    "METADATA-LIVE-NATIVE-DEV10.md",
    "METADATA-LIVE-NATIVE-DEV13-20260927.md",
    "NATIVE-BUSINESS-ROUNDTRIP-20260913.md",
    "NATIVE-DEV13-20260927.md",
    "RELEASE-PLAN-20261015.md",
    "SERVICE-CONSOLE-NATIVE-DEV10.md",
}


def _current_pages(directory):
    return {page for page in directory.glob("*.md") if page.name not in HISTORICAL_PAGES}


def test_new_product_pages_are_covered_even_with_a_date(tmp_path):
    old = tmp_path / "AUDIT-20260912.md"
    new = tmp_path / "AUDIT-20270912.md"
    for page in (old, new):
        page.write_text("# Рентген для 1С", encoding="utf-8")
    assert _current_pages(tmp_path) == {new}
    assert _has_platform_name(new.read_text("utf-8"))


@skipUnless((ROOT / ".git").exists(), "Requires the full source checkout")
def test_active_product_labels():
    # Keep explicit coverage mandatory for the entry points, including the
    # existing plans. Also pick up every new product page automatically.
    paths = _current_pages(ROOT / "docs/product")
    for pattern in SURFACES:
        files = set(ROOT.glob(pattern))
        assert files, pattern
        paths.update(files)
    violations = []
    for path in sorted(paths):
        allowed = WIRE_VALUES.get(path.relative_to(ROOT).as_posix())
        for number, line in enumerate(path.read_text("utf-8").splitlines(), 1):
            if allowed is not None and line.strip() == allowed:
                allowed = None
                continue
            if _has_platform_name(line):
                violations.append(f"{path.relative_to(ROOT)}:{number}")
    assert not violations, violations
