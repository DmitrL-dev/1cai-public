"""The installed pair may differ only in how the parser obtains verified text."""
from pathlib import Path

import pytest

from scripts.verification import semantic_bytes_cost as cost


MODULE = Path(__file__).resolve().parents[2] / "rust/workbench-runtime/src/semantic/mod.rs"
COPY = b"""fn read(source: &mut impl Capture, entry: &Entry) -> Result<String> {
    let bytes = source.read(entry)?;
    verify_bytes(entry, &bytes)?;
    String::from_utf8(bytes).map_err(|_| Failure::InvalidSource)
}
"""


def candidate():
    # Windows worktrees may use CRLF. The measured Linux build takes Git bytes.
    return MODULE.read_bytes().replace(b"\r\n", b"\n")


def test_control_keeps_inventory_documents_and_the_same_two_call_sites():
    current = candidate()
    before = cost.copying_control(current, COPY)
    prefix, suffix = current.split(cost.reader_block(current, cost.BORROW_START, cost.BORROW_SHA256))
    assert b"fn batch_inventory(" in prefix and b"pub mod documents;" in prefix
    assert suffix.count(b"with_verified_text(source, entry,") == 2
    assert before == prefix + COPY + b"""fn with_verified_text<T: Send>(
    source: &mut impl Capture,
    entry: &Entry,
    inspect: impl FnOnce(&str) -> Result<T> + Send,
) -> Result<T> {
    inspect(&read(source, entry)?)
}
""" + suffix


@pytest.mark.parametrize("fault", ["module", "copy", "both", "borrow", "absent", "duplicate", "truncated"])
def test_ambiguous_or_changed_readers_require_review(fault):
    current = candidate()
    with pytest.raises(RuntimeError):
        if fault == "module":
            cost.control(current, COPY)
        elif fault == "copy":
            cost.copying_control(current, COPY.replace(b"verify_bytes", b"unchecked"))
        else:
            bad = {
                "both": current + COPY,
                "borrow": current.replace(b"inspect(std::str", b"inspect(&str"),
                "absent": current.replace(cost.BORROW_START, b""),
                "duplicate": current + cost.BORROW_START,
                "truncated": current.split(cost.BORROW_START)[0] + cost.BORROW_START,
            }
            cost.copying_control(bad[fault], COPY)
