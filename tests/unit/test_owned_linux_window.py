"""Controls for the installed-window observer, independent of the editor API."""
import asyncio
from hashlib import sha256
import json
from pathlib import Path

import pytest

from scripts.verification.editor_workbench import owned_window as observer


INSTALL = dict(api_version="1.135.0", companion_version="0.1.21")


def observation():
    note = dict(location="Место", changed="Различие", identical="Совпадение",
                unconfirmed="Вызов не доказан", limitations=["Первое", "Второе"], partial=True)
    lines = ["Сравнение Zword. Данные частичные.", "Место", "Различие", "Совпадение", "Вызов не доказан",
             "Первое", "Второе", "Исполнение на платформе не проверялось."]
    withheld = "Документ недоступен. После восстановления доступа откройте его заново."
    raw = (Path(__file__).resolve().parents[2] / "rust/platform-research/fixtures/attached.bsl").read_bytes()
    end = raw.decode("utf-8").splitlines()[1].index("(")
    observation = dict(schema=1, installed=True, active=True, ready=False, ownedReview=True,
                       **INSTALL, source_sha256=sha256(raw).hexdigest(),
                       review_lines_sha256=[sha256(s.encode()).hexdigest() for s in lines],
                       columns=[1, 2], focus=[1, 2, 1], selections=[[8, 27, 8, 17], [1, 4, 1, end], [8, 27, 8, 17]],
                       revoked="PROJECT_FORBIDDEN", retry="PROJECT_FORBIDDEN", clean_open=[True, True],
                       concealed_sha256=[sha256(withheld.encode()).hexdigest()] * 2)
    return observation, note


def test_bind_visible_lines_return_and_revocation_without_accepting_unknown_keys():
    seen, note = observation()
    source = seen["source_sha256"]
    assert observer.verify_observation(seen, note, source, INSTALL) == seen
    for mutation in (
        dict(active=1), dict(installed=False), dict(ready=True), dict(ownedReview=False),
        dict(source_sha256="a" * 64), dict(extra="unbound"), dict(focus=[1, 2, 2]),
        dict(api_version="0.0.0"), dict(companion_version="0.0.0"),
        dict(columns=[1, 1]), dict(revoked=""), dict(retry=""), dict(clean_open=[True, False]),
        dict(selections=[*seen["selections"][:2], [8, 17, 8, 27]]),
        dict(concealed_sha256=[seen["concealed_sha256"][0], source]),
        dict(review_lines_sha256=seen["review_lines_sha256"][:-1]),
        dict(review_lines_sha256=seen["review_lines_sha256"][::-1]),
    ):
        with pytest.raises(RuntimeError, match="^OWNED_WINDOW_OBSERVATION$"):
            observer.verify_observation({**seen, **mutation}, note, source, INSTALL)
    with pytest.raises(RuntimeError, match="^OWNED_WINDOW_EXPLANATION$"):
        observer.verify_observation(seen, dict(note, partial=False), source, INSTALL)
    with pytest.raises(RuntimeError, match="^OWNED_WINDOW_OBSERVATION$"):
        observer.verify_observation(seen, dict(note, changed="Иное"), source, INSTALL)
    with pytest.raises(RuntimeError, match="^OWNED_WINDOW_CONCEAL$"):
        observer.verify_observation({"error": "CONCEAL"}, note, source, INSTALL)


def test_window_requests_have_fixed_order_and_bound(tmp_path):
    async def check():
        pipe = asyncio.StreamReader(limit=32)
        window = observer.Window(None, tmp_path / "absent", pipe, None, json.loads)
        pipe.feed_data(b"source\n")
        await window.receive("source")
        with pytest.raises(RuntimeError, match="^OWNED_WINDOW_ORDER$"):
            await window.receive("return")
        with pytest.raises(RuntimeError, match="^OWNED_WINDOW_FRAME$"):
            await window.answer({"message": "э" * 32768})
        with pytest.raises(RuntimeError, match="^OWNED_WINDOW_INCOMPLETE$"):
            await window.finish(None, None)
        pipe.feed_eof()
    asyncio.run(check())
