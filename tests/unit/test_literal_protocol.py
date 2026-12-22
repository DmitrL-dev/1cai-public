"""Strict protocol and older-binary compatibility, no platform admission."""
import pytest

from rentgen_core.errors import CoreError
from rentgen_core.rust_input import RustInputSession

HELLO = dict(protocol=1, kind="hello", implementation="rentgen-input-core", contract="submitted-zip-v1")
ENTRY = dict(entry_id=3, raw_sha256="1"*64, size_bytes=32769)
HIT = dict(line=2, excerpt="first Привет", truncated_before=False, truncated_after=True)


def session():
    return RustInputSession(None, None, authorize=lambda: None, request_literal=True)


def test_capability_must_be_requested_and_acknowledged():
    s = session()
    s._accept_hello(HELLO)
    assert not s.literal_search
    s._accept_hello(dict(HELLO, literal_search=1))
    assert s.literal_search
    legacy = RustInputSession(None, None, authorize=lambda: None)
    with pytest.raises(CoreError):
        legacy._accept_hello(dict(HELLO, literal_search=1))
    for change in ({"literal_search": True}, {"literal_search": 2}, {"literal_search": 1.0},
                   {"literal_search": 1, "unexpected": []}, {"protocol": True}):
        with pytest.raises(CoreError):
            session()._accept_hello(dict(HELLO, **change))


def read(first=None, final=None):
    s = session()
    s._accept_hello(dict(HELLO, literal_search=1))
    def request(op, **fields):
        assert op == "search_entry" and fields["entry_id"] == 3 and fields["query"] == "Привет"
        offset = fields["offset"]
        assert offset in (0, 32768)
        result = dict(entry_id=3, raw_sha256=ENTRY["raw_sha256"], total_bytes=32769, offset=offset,
                      status="hit" if offset else "more", next_offset=None if offset else 32768,
                      first_match=HIT if offset else None)
        result.update((final if offset else first) or {})
        return result
    s.request = request
    return s.search_entry(ENTRY, "Привет")


def test_verified_progress_and_distinct_skip_reasons():
    assert read() == (HIT, None)
    for reason in ("controls", "invalid_utf8", "missing"):
        assert read(final=dict(status=reason, first_match=None)) == (
            None, None if reason == "missing" else reason)


@pytest.mark.parametrize("change", [
    dict(entry_id=True), dict(raw_sha256="0"*64), dict(total_bytes=1), dict(offset=True),
    dict(next_offset=32767), dict(next_offset=None), dict(status="missing"),
    dict(first_match=HIT), dict(status="hit", first_match=HIT), dict(unexpected=None),
])
def test_refuses_invalid_progress_without_disclosing_hits(change):
    with pytest.raises(CoreError) as exc:
        read(first=change)
    assert exc.value.code == "INPUT_CORE_PROTOCOL_INVALID"


@pytest.mark.parametrize("change", [
    dict(status="controls"), dict(status="more", first_match=None), dict(status="unsupported"),
    dict(next_offset=False), dict(first_match=None), dict(raw_sha256="2"*64),
    *(dict(first_match={**HIT, **item}) for item in [
        dict(line=True), dict(line=0), dict(line=32769), dict(excerpt="wrong"),
        dict(excerpt="Привет\n"), dict(excerpt="Привет\ud800"), dict(excerpt="Привет" + "я"*507),
        dict(truncated_after=0), dict(truncated_before=None), dict(extra=1)]),
])
def test_refuses_malformed_final_reply(change):
    with pytest.raises(CoreError) as exc:
        read(final=change)
    assert exc.value.code == "INPUT_CORE_PROTOCOL_INVALID"
