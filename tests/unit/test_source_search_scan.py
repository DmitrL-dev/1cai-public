"""Platform-independent tests of literal scanning over already decoded input."""
import pytest

from rentgen_core.source_search import SCAN_CHARS, _first_match


def test_control_class_and_allowed_whitespace():
    for code in range(256):
        expected = (None, "controls") if code < 32 and code not in (9, 10, 13) else (1, None)
        assert _first_match(chr(code) + "я", "я", lambda: None) == expected


def test_cross_chunk_match_keeps_absolute_index_and_checkpoints():
    seen = []
    text = "ю" * (SCAN_CHARS * 2 - 1) + "😀Б"
    assert _first_match(text, "😀Б", lambda: seen.append(True)) == (2 * SCAN_CHARS - 1, None)
    assert len(seen) == 5


def test_late_control_invalidates_an_early_match():
    assert _first_match("hit" + "a" * SCAN_CHARS + chr(1), "hit", lambda: None) == (None, "controls")


def test_checkpoint_can_interrupt_during_search():
    calls = []
    def check():
        calls.append(True)
        if len(calls) == 4:
            raise InterruptedError
    with pytest.raises(InterruptedError):
        _first_match("a" * SCAN_CHARS + "b", "b", check)
