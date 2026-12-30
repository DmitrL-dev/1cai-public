"""Keep the active product labels separate from external platform identifiers."""
from html import unescape
from pathlib import Path
import re
from unittest import skipUnless


ROOT = Path(__file__).resolve().parents[2]
SURFACES = (
    "README.md", "ROADMAP.md", "GETTING_STARTED.md", "docs/README.md",
    "integrations/vscode-rentgen/README.md", "integrations/open-editor/README.md",
    "integrations/expense-bsl/README.md", "rust/posting-core/README.md",
    "pyproject.toml", "packaging/core/README.md", "scripts/verification/export_core_kit.py",
    "scripts/release/prepare_experimental_linux.py", "scripts/release/prepare_owned_linux.py",
    "scripts/release/EXPERIMENTAL-LINUX.md", "scripts/release/OWNED-LINUX-KIT.md",
    "scripts/release/RELEASE-PLAN-CONTRACT.md",
    "docs/assets/*.svg", "site/*.html", "site/site.js", "site/assets/*.svg",
    "rentgen_core/**/*.py", "rentgen_graph/**/*.py", "rentgen_diagnostics/**/*.py",
    "go/internal/scanner/scanner.go", "scripts/verification/verify_native_platform.py",
    "rentgen_core/gui_assets/*.html", "rentgen_core/gui_assets/*.js",
    "integrations/vscode-rentgen/package.json", "integrations/vscode-rentgen/build.py",
    "integrations/vscode-rentgen/extension.cjs", "integrations/vscode-rentgen/lib/*.cjs",
    "integrations/open-editor/prepare.py", "integrations/open-editor/repair_model.py",
    "rust/posting-core/Cargo.toml", "rust/posting-core/src/**/*.rs",
    "docs/product/INDEPENDENT-RUNTIME.md", "docs/product/PLATFORM-ACCEPTANCE.md",
    "docs/product/READINESS.md", "docs/product/DIAGNOSTIC-KERNEL.md",
    "rust/diagnostic-core/*.md", ".github/pull_request_template.md", "requirements-rentgen.txt",
    "rust/posting-core/web/*.html", "rust/posting-core/web/*.js",
    "integrations/expense-bsl/ExpenseDemo/**/*.xml", "integrations/expense-bsl/ExpenseDemo/**/*.bsl",
)
LINK = re.compile(r"""https?://[^\s<>"']+|\b(?:href|src|srcset)\s*=\s*(?:"[^"]*"|'[^']*')""", re.I)
PLATFORM = re.compile(r"\b1[C\u0421]\b", re.I)  # Latin and Cyrillic C.
LOCAL_TARGET = re.compile(r"\]\((?:[\w.-]+/)*[\w.-]+\.md#[\w-]+\)")
# Keep the exact source discriminator used by existing migration receipts.
HISTORICAL_SOURCE = 'evidence["source"] == "real 1C/YAxUnit on a new owned file infobase",'


def _has_platform_name(line):
    visible = LOCAL_TARGET.sub("]", unescape(line))
    return PLATFORM.search(LINK.sub(" ", visible)) is not None


def test_product_name_boundaries():
    assert _has_platform_name("<title>Рентген для 1С</title>")
    assert _has_platform_name('content="1C:Enterprise"')
    assert _has_platform_name('<a href="/1c/">1&#x421;</a>')
    assert _has_platform_name('[1С](GUIDE.md#native-1c)')
    assert not _has_platform_name('[Платформа](GUIDE.md#native-1c)')
    assert not _has_platform_name('1cv8.exe /1cai-public/ href="/1c/" xmlns="http://v8.1c.ru/8.3/MDClasses"')


@skipUnless((ROOT / ".git").exists(), "Requires the full source checkout")
def test_active_product_labels():
    violations = []
    for pattern in SURFACES:
        files = sorted(ROOT.glob(pattern))
        assert files, pattern
        for path in files:
            for number, line in enumerate(path.read_text("utf-8").splitlines(), 1):
                if path == ROOT / "rentgen_core/metadata_runs.py" and line.strip() == HISTORICAL_SOURCE:
                    continue
                if _has_platform_name(line):
                    violations.append(f"{path.relative_to(ROOT)}:{number}")
    assert not violations, violations
