#!/usr/bin/env python3
"""Dependency-free checks for the public static Pages artifact. Run from any cwd."""
from __future__ import annotations
import json
import re
from hashlib import sha256
from html.parser import HTMLParser
from pathlib import Path
from struct import unpack
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[2]
SITE = ROOT / 'site'
# Unmodified captures from expense-offline (52706264798) and
# expense-debug-linux (52750176887, 52778661792), independently pinned per scene.
CAPTURES = {
    'assets/expense-a3a0226.png': ((1440, 950), 'a571d1940ed35087fad97d580f46d0d7613827b517b09e5150ce31da5e34e26e'),
    'assets/expense-correction-ada1959.png': ((1280, 1024), 'ceb631ba56093e7f3f18331f6cb52d78ad98522ef20fb2e897029eda4ad989d6'),
    'assets/expense-debug-ada1959.png': ((1120, 774), 'df2ef30f1693384cd50827aae047b935ddc86922b04968789ec0873b7b6b554b'),
    'assets/expense-print-3fefeef.png': ((840, 772), 'ed05d43547c4f814a529567a0af137ad21f703b9176acadb4f7aca1c4961593c'),
}
PNG_SIZES = {
    **{name: size for name, (size, _) in CAPTURES.items()},
    'assets/ide-concept/review.png': (1600, 1060),
    'assets/ide-concept/assistant.png': (1600, 1060),
}

class Document(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.ids: list[str] = []
        self.links: list[tuple[str, str]] = []
        self.els: list[tuple[str, dict[str, str]]] = []
    def handle_starttag(self, tag, attributes):
        attrs = dict(attributes)
        self.els.append((tag, attrs))
        if 'id' in attrs:
            self.ids.append(attrs['id'])
        for key in ('href', 'src'):
            if attrs.get(key):
                self.links.append((tag, attrs[key]))
        assert not any(key.startswith('on') for key in attrs), f'Inline handler in {tag}'


def validate() -> None:
    assert SITE.is_dir(), 'Missing site/'
    assert not any(path.is_symlink() for path in SITE.rglob('*')), 'Site artifact must not contain symlinks'
    files = sorted(path for path in SITE.rglob('*') if path.is_file())
    assert (SITE / '.nojekyll').is_file(), 'Missing .nojekyll'
    assert (SITE / '404.html').is_file(), 'Missing 404 page'
    assert all(path.suffix.lower() in {'.html', '.css', '.js', '.svg', ''}
               or path.relative_to(SITE).as_posix() in PNG_SIZES for path in files), 'Unexpected site artifact'
    for name, dimensions in PNG_SIZES.items():
        path = SITE / name
        assert path.is_file() and path.stat().st_size < 350_000, f'Missing or oversized PNG: {name}'
        raw = path.read_bytes()
        assert len(raw) >= 33 and raw.startswith(b'\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR'), f'Invalid PNG: {name}'
        assert unpack('>II', raw[16:24]) == dimensions, f'Wrong PNG dimensions: {name}'
        if name in CAPTURES:
            assert sha256(raw).hexdigest() == CAPTURES[name][1], f'Unexpected expense screenshot: {name}'
    size = sum(path.stat().st_size for path in files)
    assert size < 1_100_000, f'Static artifact unexpectedly large: {size} bytes'
    for page in SITE.glob('*.html'):
        markup = page.read_text(encoding='utf-8')
        assert '<html lang="ru"' in markup, f'{page.name}: missing language'
        assert 'name="viewport"' in markup, f'{page.name}: missing viewport'
        assert re.search(r'<title>.+?</title>', markup), f'{page.name}: missing title'
        doc = Document()
        doc.feed(markup)
        assert len(set(doc.ids)) == len(doc.ids), f'{page.name}: duplicate id'
        for tag, target in doc.links:
            parsed = urlsplit(target)
            if parsed.scheme or parsed.netloc:
                assert parsed.scheme == 'https', f'Insecure external URL: {target}'
                assert tag not in {'script', 'img'}, f'Unexpected external dependency: {target}'
                assert parsed.hostname in {'github.com', 'dmitrl-dev.github.io'}, f'Unexpected external destination: {target}'
                repo_prefix = '/DmitrL-dev/1cai-public/blob/main/'
                if parsed.hostname == 'github.com' and parsed.path.startswith(repo_prefix):
                    repo_path = (ROOT / unquote(parsed.path[len(repo_prefix):])).resolve()
                    assert repo_path.is_relative_to(ROOT) and repo_path.is_file(), f'Missing repository document: {target}'
            elif parsed.path:
                if parsed.path == '/1cai-public/':
                    assert page.name == '404.html'
                    continue
                local = (page.parent / unquote(parsed.path)).resolve()
                assert local.is_relative_to(SITE), f'Link leaves artifact: {target}'
                assert local.is_file(), f'Broken local asset: {target}'
            if not parsed.path and not parsed.scheme and parsed.fragment:
                assert unquote(parsed.fragment) in doc.ids, f'Broken anchor: {target}'
        for tag, attrs in doc.els:
            for key in ('aria-controls', 'aria-labelledby'):
                for ref in attrs.get(key, '').split():
                    assert ref in doc.ids, f'Unresolved {key}: {ref}'
            if tag == 'img':
                assert 'alt' in attrs, 'Missing image alternative'
        if page.name == 'index.html':
            assert sum(tag == 'h1' for tag, _ in doc.els) == 1, 'Expected one h1'
            tabs = [attrs for _, attrs in doc.els if attrs.get('role') == 'tab']
            panels = [attrs for _, attrs in doc.els if attrs.get('role') == 'tabpanel']
            assert len(tabs) == len(panels) == 3, 'Expected three walkthrough steps'
            assert sum(tab.get('aria-selected') == 'true' for tab in tabs) == 1
            assert sum('hidden' not in panel for panel in panels) == 1
            assert 'не скриншот продукта' in markup.lower(), 'Missing illustration disclosure'
            assert 'Синтетический пример' in markup, 'Missing demo disclosure'
            assert 'Не запускались в демо' in markup, 'Demo must not fabricate checks'
            assert 'core-v0.1.0-dev19' in markup and 'companion-v0.1.20' in markup
            assert 'локальный GUI' in markup and 'release-dev19-publication-20261015.json' in markup
            assert 'id="nextgen"' in markup and 'IDE-DEVELOPMENT-PLAN.md' in markup
            assert 'Статические макеты' in markup and 'не снимки работающей IDE' in markup
            assert 'Новая среда ещё не входит' in markup
            assert 'id="expense"' in markup and 'СНИМОК РАБОТАЮЩЕЙ ФОРМЫ' in markup
            expense = markup.split('id="expense"', 1)[1].split('</section>', 1)[0].replace('\xa0', ' ')
            assert re.findall(r'Снимок сборки ([a-f0-9]{7})\.', expense) == ['a3a0226', 'ada1959', 'ada1959', '3fefeef']
            evidence = 'docs/product/evidence/expense-9fff05a.json'
            receipt = json.loads((ROOT / evidence).read_text(encoding='utf-8'))
            assert receipt['source'] == '9fff05a404a8c5f84b6e3799afa828674c4030dc' and receipt['run'] == 52798264039
            assert receipt['workflow_passed'] is False and receipt['native_session'] is False
            assert receipt['local']['html'] == '2d2c51cf69ed130d84ac47fef95842815dc55c29616b686520129422c2d2899a'
            preview = receipt['browser_details']['print']
            assert preview['screenshot'] == CAPTURES['assets/expense-print-3fefeef.png'][1]
            assert preview['pdf']['pages'] == 1 and preview['pdf']['paper'] == 'A4'
            pdf = receipt['print_pdf']
            assert preview['long'] == {key: pdf[key] for key in (
                'document', 'lines', 'totals', 'pages', 'scenario_sha256', 'pdf_sha256', 'form_sha256')}
            assert (pdf['document'], pdf['lines'], pdf['totals'], pdf['pages'], pdf['paper']) == ('RN-LONG', 32, 32, 3, 'A4')
            assert pdf['repeated_headers'] == 2
            continued = receipt['transfer']['continued']
            assert (continued['from_entries'], continued['entries'], continued['document']) == (11, 12, 'RN-003')
            assert continued['closing_milli']['CABLE'] == 116250 and continued['closing_milli']['SOCKET'] == 37000
            assert continued['restart_retry_identical'] is True and continued['source_unchanged'] is True
            assert receipt['portable']['expense-macOS-chromium-intel']['runner_label'] == 'macos-15-intel'
            assert receipt['unresolved'] == [
                {'job': 163430148031, 'error': 'EXPENSE_WINDOW_NO_EDITOR_67'},
                {'job': 163430148153, 'error': 'EXPENSE_WINDOWS_NO_EDITOR_67'},
                {'job': 163430148138, 'platform': 'macos-26 Chromium', 'status': 'cancelled'},
            ]
            for expected in (
                'Форма не входит в опубликованные пакеты', 'Снимки получены в Chromium на Linux',
                'rust/posting-core/fixtures/expense.json', 'после шага 6 по шаг 8 включительно',
                'CABLE', 'Запрос к регистру', 'Было 107,5 м', 'выдали 7,5 м', 'вернули 12,5 м',
                '112,5 м кабеля', 'По документам', 'Проведение · шаг 1', 'до начала периода',
                'нажмите «Печатная форма»', 'действующая ревизия 3',
                'ПЕЧАТНАЯ ФОРМА · RN-001</span>В Chromium на Linux этот пример занял одну страницу A4 в PDF. Снимок сборки 3fefeef.',
                'RN-LONG', 'На трёх страницах A4 сохранились все 32 строки и 32 итога по товарам',
                'При переносе таблиц повторились заголовки', 'rust/posting-core/TRANSFER.md',
                'из полной копии и дополнения восстановили журнал на шаге 11',
                'На шаге 12 по накладной RN-003 выдали 3,75 м кабеля и 3 розетки',
                'Осталось 116,25 м кабеля и 37 розеток', 'ту же квитанцию без второго списания',
                'Исходный журнал остался на шаге 11',
                'В сборке 9fff05a', 'actions/runs/52798264039">прошли 10 из 13 заданий</a>',
                'Chromium под Linux, Windows и macOS 15 (Intel)', 'Firefox и WebKit под Linux',
                'Проверку Chromium под macOS 26 (ARM64)',
                'runs/52798264039/job/163430148138">отменили до запуска</a> из-за нехватки свободных машин',
                'Под Linux и Windows VSCodium получил исходный текст модуля',
                'При последнем опросе на строке 67 в обоих окнах не было активного редактора',
                'Клиент исходной платформы не запускали',
                f'blob/main/{evidence}">Проверки и ограничения 9fff05a</a>',
                'INDEPENDENT-RUNTIME.md', 'rust/posting-core/README.md',
            ):
                assert expected in expense, f'Missing expense example or qualification: {expected}'
            images = [attrs for tag, attrs in doc.els if tag == 'img' and attrs.get('src', '').endswith('.png')]
            assert [attrs['src'] for attrs in images] == list(PNG_SIZES), 'Expected the actual form before both IDE concepts'
            for attrs in images:
                name = attrs['src']
                assert (attrs.get('width'), attrs.get('height')) == tuple(map(str, PNG_SIZES[name])), name
                assert attrs['alt'].strip() and ('a', name) in doc.links, f'Missing PNG description or link: {name}'
    js = (SITE / 'site.js').read_text()
    assert not re.search(r'\b(fetch|XMLHttpRequest|localStorage|sessionStorage|eval)\s*[.(]', js), 'Unexpected network/storage/dynamic code'
    css = (SITE / 'styles.css').read_text()
    assert 'prefers-reduced-motion:reduce' in css
    assert 'focus-visible' in css
    assert '@import' not in css and 'http' not in css, 'Unexpected external CSS dependency'
    print(f'PASS: {len(files)} files; {size:,} bytes; assets, anchors, tab relationships, privacy and content boundaries checked.')
    print('Browser rendering, interaction, contrast and external HTTP status are separate checks.')

if __name__ == '__main__':
    validate()
