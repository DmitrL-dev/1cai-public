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
# Pin the unmodified expense-offline and expense-debug-linux images from
# the runs named by each caption. The trial is from expense-offline 53096630692.
CAPTURES = {
    'assets/expense-a3a0226.png': ((1440, 950), 'a571d1940ed35087fad97d580f46d0d7613827b517b09e5150ce31da5e34e26e'),
    'assets/expense-correction-ada1959.png': ((1280, 1024), 'ceb631ba56093e7f3f18331f6cb52d78ad98522ef20fb2e897029eda4ad989d6'),
    'assets/expense-debug-ada1959.png': ((1120, 774), 'df2ef30f1693384cd50827aae047b935ddc86922b04968789ec0873b7b6b554b'),
    'assets/expense-print-3fefeef.png': ((840, 772), 'ed05d43547c4f814a529567a0af137ad21f703b9176acadb4f7aca1c4961593c'),
    'assets/expense-impact-6839a2d.png': ((360, 800), '63b99cea45139e3975fd6a3ed2f12db13da71bd3dac7e417e5ec25c8554c835e'),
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


def check_expense_debug(expense: str) -> None:
    """Bind the public example and both screenshots to the same actual page."""
    evidence = 'docs/product/evidence/expense-033bcdf.json'
    current = json.loads((ROOT / evidence).read_bytes())
    assert (current['source'], current['tree']) == (
        '033bcdfcaeb53b270df7602f5b6b846028397c9e', '770dba66fe5c6204ed7ae44f1824531213eff632')
    assert (current['schema'], current['run'], current['attempt']) == (9, 53138016244, 1)
    assert current['workflow_passed'] is True and not current['unresolved']
    assert current['native_session'] is current['release_authority'] is False
    assert len(current['jobs']) == len(set(current['jobs'].values())) == 20
    assert current['jobs']['independent (window)'] == 164550119727
    assert current['jobs']['portable (windows-2022, cli)'] == 164550119961
    assert f'blob/main/{evidence}">Проверки и ограничения 033bcdf</a>' in expense
    debug = current['browser_details']['debug']
    assert debug['html'] == current['local']['html']
    assert debug['scenario'] == current['local']['scenario']
    assert debug['example'] is debug['example_cancelled'] is debug['scenario_unchanged'] is True
    assert (debug['step'], debug['events'], debug['decision']) == (6, 25, 93)
    assert debug['conditions'] == dict(hits=[17, 21, 17], invalid=3, no_wrap=True,
                                       unchanged_on_error=True, reverse_plain=True, shortage=24)
    hosts = list(current['portable'].values())
    assert len(hosts) == 6 and all(item['checks']['example'] is True for item in hosts)
    for report in [debug, *hosts]:
        assert (report['source'], report['run'], report['attempt']) == (current['source'], str(current['run']), '1')
        assert report['offline'] is True and report['requests'] == [] and report['html'] == debug['html']
    for key, suffix, size in [('screenshot', '', (1120, 908)), ('narrow', '-narrow', (360, 800))]:
        path = f'docs/product/evidence/expense-debug{suffix}-033bcdf.png'
        raw = (ROOT / path).read_bytes()
        assert raw.startswith(b'\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR') and unpack('>II', raw[16:24]) == size
        assert sha256(raw).hexdigest() == debug[key]
        assert f'blob/main/{path}"' in expense
    for host in ('windows', 'linux'):
        window = current['windows'][host]
        assert window['installed_bytes_rechecked'] is True and window['process_tree_closed'] is True
        step = window['observation']
        assert step['lines'] == [67, 71, 92, 93, 92] and step['variables'][2] == 'custom'
        assert (step['requested'], step['available'], step['movements']) == (110000, 107500, 0)
        assert current['debuggers'][host]['dap']['conditional']['event_indexes'] == [16, 20, 23, 22, 23, 24, 23, 20]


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
            assert re.findall(r'Снимок сборки ([a-f0-9]{7})\.', expense) == ['a3a0226', 'ada1959', 'ada1959', '3fefeef', '6839a2d', '2753688']
            check_expense_debug(expense)
            evidence = 'docs/product/evidence/expense-2753688.json'
            receipt = json.loads((ROOT / evidence).read_text(encoding='utf-8'))
            assert receipt['source'] == '27536886de17c09bdf6e8dfc727f381f3476a45b'
            assert receipt['tree'] == '2bed9bf66b9d37b334dfd700bd25a111be5abfbb'
            assert (receipt['schema'], receipt['run'], receipt['attempt']) == (4, 53096630692, 1)
            assert receipt['workflow_passed'] is True and receipt['release_authority'] is False
            assert receipt['native_session'] is False
            replay = receipt['local']
            assert replay['html'] == '0156a06b1a73c548c5bb021b8b60a9193ed1ec40e4bc1cca78cc88df25cd6e25'
            assert replay['wasm'] == 'ebcd1f8423b48897d93ce8f7e50f6f688e56efff1003e52225191307e5fc4891'
            preview = receipt['browser_details']['print']
            pdf, transfer, warehouse = receipt['print_pdf'], receipt['transfer'], receipt['warehouse']
            portable = receipt['portable']
            for part in (replay, preview, pdf, transfer, warehouse, *portable.values()):
                assert part['source'] == receipt['source'] and part['native_session'] is False
                assert (part['run'], part['attempt']) == (str(receipt['run']), str(receipt['attempt']))
            assert preview['cli'] == transfer['cli'] == warehouse['cli'] == replay['cli']
            assert preview['html'] == replay['html'] and preview['print_form'] == replay['print_form']
            assert preview['screenshot'] == CAPTURES['assets/expense-print-3fefeef.png'][1]
            assert preview['pdf']['pages'] == 1 and preview['pdf']['paper'] == 'A4'
            assert (preview['issued_at'], preview['verified_through'], preview['revision']) == (9, 10, 3)
            assert preview['draft_unchanged'] is True and preview['print_media_isolated'] is True
            assert preview['long'] == {key: pdf[key] for key in (
                'document', 'lines', 'totals', 'pages', 'scenario_sha256', 'pdf_sha256', 'form_sha256')}
            assert (pdf['document'], pdf['lines'], pdf['totals'], pdf['pages'], pdf['paper']) == ('RN-LONG', 32, 32, 2, 'A4')
            assert pdf['page_rows'] == [{'lines': 28, 'totals': 0}, {'lines': 4, 'totals': 32}]
            assert pdf['repeated_headers'] == 1 and pdf['numbered_pages'] == 2
            query = receipt['query']
            assert (query['table'], query['after'], query['through']) == ('Обороты', 6, 8)
            assert query['rows'] == [['CABLE', 107500, 7500, 12500, 112500]]
            delta = transfer['delta']
            assert (delta['base_entries'], delta['added_entries'], delta['entries']) == (10, 1, 11)
            assert delta['full_backup_identical'] is True
            continued = transfer['continued']
            assert (continued['from_entries'], continued['entries'], continued['document']) == (11, 12, 'RN-003')
            assert continued['closing_milli']['CABLE'] == 116250 and continued['closing_milli']['SOCKET'] == 37000
            assert continued['restart_retry_identical'] is True and continued['source_unchanged'] is True
            compared = transfer['return_check']
            assert (compared['base_entries'], compared['current_entries']) == (11, 12)
            assert compared['extended_sha256'] == '69760e03bb6ed80ad65334d12f6d4b221f95d729cb20e01bfc36a4d1f5dc4218'
            assert all(compared[key] is True for key in ('inputs_unchanged', 'pin_refused', 'reverse_refused'))
            controls = warehouse['controls']
            assert controls['correction'] == {'rejected_milli': 121000, 'posted_milli': 115000, 'revision': 3}
            resumed = controls['resumed']
            assert (resumed['base_entries'], resumed['entries'], resumed['connected_before_eof']) == (3, 5, 2)
            assert (resumed['posted'], resumed['refused'], resumed['closing_milli']) == (1, 1, 0)
            assert all(resumed[key] is True for key in ('policy_absent', 'restart_retries_identical',
                                                        'restored_retries_identical', 'source_unchanged'))
            cancel = controls['cancellation']
            assert (cancel['document'], cancel['granted_revision'], cancel['cancelled_revision'],
                    cancel['reposted_revision'], cancel['returns']) == ('RN-001', 1, 2, 3, 1)
            assert all(cancel[key] is True for key in ('pregrant_denied', 'other_denied', 'exact_receipt',
                                                       'retry_identical', 'revoked_retry_denied', 'repost_protected'))
            quantity = controls['quantity']
            assert (quantity['document'], quantity['granted_revision'], quantity['line'],
                    quantity['previous_milli'], quantity['new_milli'], quantity['revision']) == ('RN-001', 1, 3, 5000, 107500, 3)
            assert quantity['closing_milli']['CABLE'] == 5000 and quantity['rejected_milli'] == 113500
            assert all(quantity[key] is True for key in ('scope_enforced', 'rejected_unchanged',
                                                         'duplicate_sku_preserved', 'exact_receipt', 'history_v3_pair'))
            race, lost = controls['quantity_race'], controls['quantity_disconnect']
            assert (race['choices_milli'], race['accepted'], race['refused']) == ([102500, 107500], 1, 1)
            assert race['connected_before_eof'] == 2 and race['error'] == lost['other_error'] == 'STALE_REVISION'
            assert (lost['cut_milli'], lost['other_milli'], lost['closing_milli']['CABLE']) == (107500, 102500, 5000)
            assert lost['entries_before_retry'] == race['entries'] == 3
            for case in (race, lost):
                assert (case['clients'], case['line'], case['revision']) == (2, 3, 3)
                assert all(case[key] is True for key in ('shared_request_id', 'history_v3_pair', 'backup_unchanged'))
            assert all(lost[key] is True for key in ('listener_survived', 'restart_retry_exact', 'revoked_retry_denied',
                                                     'restored_retry_identical', 'restored_stale_refused', 'history_unchanged'))
            assert len(portable) == 6 and {(p['platform'], p['engine']) for p in portable.values()} == {
                ('linux', 'chromium'), ('linux', 'firefox'), ('linux', 'webkit'), ('darwin', 'chromium'), ('win32', 'chromium')}
            for name, label, arch, version in (
                ('expense-macOS-chromium', 'macos-26', 'arm64', '26.7.3'),
                ('expense-macOS-chromium-intel', 'macos-15-intel', 'x64', '15.8.3'),
            ):
                mac = portable[name]
                assert (mac['platform'], mac['engine'], mac['runner_label']) == ('darwin', 'chromium', label)
                assert (mac['arch'], mac['product_version']) == (arch, version)
                assert mac['sandbox_flags_checked'] is True
            for profile in portable.values():
                assert profile['offline'] is True and profile['requests'] == profile['page_errors'] == []
                assert all(profile[key] == replay[key] for key in ('html', 'wasm', 'query', 'print_form'))
                assert profile['checks']['print_preview_matched'] is True and profile['checks']['query_matched'] is True
            upgrade = receipt['upgrade']
            old, form = upgrade['warehouse'], upgrade['browser']
            for stamp in (old, form):
                assert stamp['source'] == receipt['source'] and stamp['native_session'] is False
                assert (stamp['run'], stamp['attempt']) == (str(receipt['run']), str(receipt['attempt']))
                assert stamp['cli'] == replay['cli']
                assert stamp['previous_source'] == 'fb8fb4132b10bf5d191af803559473aed2564e1b'
                assert stamp['previous_cli'] == 'd8de766d6e9f956455d253550769bedfbe5b9a9f8b0bb1f86ab114db1f84922b'
            assert form['html'] == replay['html'] and form['wasm'] == replay['wasm']
            narrow, = [item for item in replay['reports'] if item['name'] == 'impact-narrow']
            assert narrow['screenshot'] == CAPTURES['assets/expense-impact-6839a2d.png'][1]
            assert (narrow['steps'], narrow['after'], narrow['missing'], narrow['movements']) == (10, 6, 4, 10)
            assert all(narrow[key] is True for key in ('offline', 'comparison_matched', 'draft_unchanged'))
            closing = {row['sku']: row['closing_milli'] for row in receipt['register']['balances']}
            assert closing['CABLE'] == 117500 and closing['SOCKET'] == 34000
            assert form['offline'] is True and form['requests'] == [] and form['backup_bytes_in_browser'] is False
            assert all(form[key] is True for key in ('draft_preserved', 'focus_restored', 'scenario_unchanged',
                                                     'previous_matches_recorded_cli', 'report_matched'))
            assert form['balances'] == [['CABLE', 5000, 107500], ['SOCKET', 36000, 36000],
                                        ['SWITCH', 24000, 24000], ['DUCT', 75000, 75000]]
            assert (old['base_entries'], old['current_entries'], old['missing_steps']) == (1, 3, [2, 3])
            assert old['reversals'] == [[2, 1], [2, 1]]
            assert len(old['controls']) == 21 and all(flag is True for flag in old['controls'].values())
            assert all(old['controls'][key] for key in ('old_restore_identical', 'new_restore_identical',
                                                        'restored_retries_identical', 'policy_absent'))
            assert len(upgrade['comparison']['register']['movements']) == 4
            assert receipt['unresolved'] == [] and len(receipt['jobs']) == len(set(receipt['jobs'].values())) == 14
            assert receipt['jobs']['independent (window)'] == 164420631089
            assert receipt['jobs']['portable (windows-2022, cli)'] == 164420631112
            for os_name in ('linux', 'windows'):
                result = receipt['windows'][os_name]
                assert (result['source'], result['tree'], result['run'], result['attempt']) == (
                    receipt['source'], receipt['tree'], str(receipt['run']), str(receipt['attempt']))
                assert result['native_session'] is False and result['process_tree_closed'] is True
                assert result['install']['version'] == '1.135.06055' and result['installed_bytes_rechecked'] is True
                observation = result['observation']
                assert observation['lines'] == [67, 71, 93, 92] and observation['callers'] == [48] * 4
                assert observation['reasons'] == ['entry', 'step', 'breakpoint', 'step']
                assert (observation['requested'], observation['available'], observation['movements']) == (110000, 107500, 0)
                assert all(observation[key] is True for key in ('installed', 'disconnect', 'adapter_exit_observed',
                                                               'stdout_close_observed', 'stale_frame', 'stale_variables',
                                                               'terminated'))
            moved = controls['quantity_transfer']
            assert (moved['containers'], moved['moves'], moved['original_entries'], moved['final_entries']) == (3, 2, 3, 4)
            assert moved['closing_milli'] == {'CABLE': 120000, 'SOCKET': 40000, 'SWITCH': 24000, 'DUCT': 75000}
            assert all(moved[key] is True for key in ('preserved_uids', 'policy_absent', 'wrong_pin_refused',
                                                      'overwrite_refused', 'original_reply_exact', 'stale_refused',
                                                      'changed_retry_refused', 'denied_before_regrant', 'single_return',
                                                      'final_backup_identical'))
            trial = receipt['trial']
            assert trial == json.loads((ROOT / 'rust/posting-core/fixtures/trial-expected.json').read_text(encoding='utf-8'))
            assert (trial['step'], trial['line'], trial['old_milli'], trial['new_milli']) == (6, 3, 50000, 47500)
            assert [s['step'] for s in trial['steps']] == [6, 7, 10]
            assert [s['after']['status'] for s in trial['steps']] == ['OK', 'STALE_REVISION', 'OK']
            assert [trial['steps'][-1][k]['reverses_step'] for k in ('before', 'after')] == [7, 6]
            assert all(row['before_milli'] == row['after_milli'] for row in trial['balances'])
            view, = [item for item in replay['reports'] if item['name'] == 'trial']
            trial_image = 'docs/product/evidence/expense-trial-2753688.png'
            image = (ROOT / trial_image).read_bytes()
            assert image.startswith(b'\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR') and unpack('>II', image[16:24]) == (1280, 960)
            assert sha256(image).hexdigest() == view['screenshot'] == '67c38c433c10c153fb310cef9cab3b8475950aea218fb3fede06bd8750793aae'
            assert f'blob/main/{trial_image}">Снимок сборки 2753688.</a>' in expense
            assert view['affected'] == [6, 7, 10] and view['boundary_milli'] == [47500, 47501]
            assert all(view[key] is True for key in ('offline', 'history_intact', 'draft_intact'))
            assert all(x['checks']['trial_matched'] and x['checks']['trial_history_intact'] for x in portable.values())
            variant = json.loads((ROOT / 'rust/posting-core/fixtures/expense.json').read_text(encoding='utf-8'))
            variant['commands'][5]['lines'][2]['milli'] = 47500
            copied = json.dumps(variant, ensure_ascii=False, separators=(',', ':')).encode('utf-8')
            pin = sha256(copied).hexdigest()
            assert len(copied) == 1341 and pin == trial['trial_sha256'] == receipt['trial_copy_sha256']
            assert replay['trial_copy'] == receipt['windows_cli']['trial_copy'] == view['trial_copy'] == pin
            assert all(x['checks']['trial_copy_matched'] is True and x['trial_copy'] == pin for x in portable.values())
            reopened, = [item for item in replay['reports'] if item['name'] == 'trial-reopened']
            assert reopened['trial_copy'] == pin and reopened['offline'] is True and not reopened['requests']
            assert (reopened['steps'], reopened['selected'], reopened['next'], reopened['reverses']) == (
                10, 'OK', 'STALE_REVISION', [6, 6])
            for expected in (
                'Наша цель — полностью заменить исходную платформу в работе предприятия',
                'Форма не входит в опубликованные пакеты', 'Снимки получены в Chromium на Linux',
                'rust/posting-core/fixtures/expense.json', 'после шага 6 по шаг 8 включительно',
                'CABLE', 'Запрос к регистру', 'Было 107,5 м', 'выдали 7,5 м', 'вернули 12,5 м',
                '112,5 м кабеля', 'По документам', 'Проведение · шаг 1', 'до начала периода',
                'нажмите «Печатная форма»', 'действующая ревизия 3',
                'ПЕЧАТНАЯ ФОРМА · RN-001</span>В Chromium на Linux этот пример занял одну страницу A4 в PDF. Снимок сборки 3fefeef.',
                'RN-LONG заняла два пронумерованных листа A4', 'На первом листе 28 строк',
                'На втором повторился заголовок таблицы, за ним идут ещё 4 строки и все 32 итога по товарам',
                'rust/posting-core/TRANSFER.md',
                'из полной копии и дополнения восстановили журнал на шаге 11',
                'На шаге 12 по накладной RN-003 выдали 3,75 м кабеля и 3 розетки',
                'Осталось 116,25 м кабеля и 37 розеток', 'ту же квитанцию без второго списания',
                'Исходный журнал остался на шаге 11',
                'Сравнение двух полных копий показало, что в старой нет выдачи по RN-003',
                'Обе копии остались без изменений',
                'журнал восстановили на шаге 3 и заново выдали права двум пользователям',
                'Оба одновременно запросили по 5 м', 'Первую накладную провели, по второй отказали из-за нехватки кабеля',
                'Остаток составил 0 м', 'После перезапуска каждый получил прежний ответ на повторный запрос',
                'отменить только ревизию 1 накладной RN-001', 'Повтор отмены вернул ту же квитанцию',
                'Товар вернулся на склад один раз', 'прежнее право не позволило отменить ревизию 3',
                'В проверке на Linux сотруднику разрешили изменить количество в третьей строке RN-001 с 5 до 107,5 м',
                'Попытку изменить вторую строку отклонили', 'В ней осталось 7,5 м того же кабеля',
                'Всего выдали 115 м, на складе осталось 5 м',
                'Что изменится при возврате?', 'Сам журнал при просмотре не меняется',
                'Уйдут четыре команды и десять движений', 'Кабеля останется 107,5 м вместо 117,5 м',
                'Розеток будет 36 вместо 34', 'Сверить отчёт JSON',
                'первая копия вернула бы остаток с 5 до 107,5 м', 'Исчезли бы четыре движения',
                'обе копии восстановили в разные каталоги', 'Подлинность самих копий браузер не проверяет',
                'Из двух вариантов, 102,5 и 107,5 м, сохранился один', 'связь оборвалась до получения ответа',
                'После восстановления повтор вернул прежнюю квитанцию', 'В журнале осталось три записи',
                'В сборке 033bcdf', 'actions/runs/53138016244">прошли 20 из 20 заданий</a>',
                'Открыть пример с отказом', 'для RN-002 не хватает 2,5 м кабеля', 'Позиция.sku = "CABLE"',
                'На событии 21 к 60 м прибавляют 50 м', 'На событии 17 видно первое слагаемое',
                'Что изменится, если выдать на 2,5 м меньше?', 'В третьей строке подставьте 47,5 м',
                'Отмена коснётся шага 6 вместо шага 7', 'Конечные остатки совпадут',
                'Нажмите «Сохранить копию»', 'все десять шагов',
                'журнал дважды перенесли между тремя контейнерами без сети', 'Права выдали заново',
                'Автономную накладную проверили без сети в Chromium на macOS 26 (Apple Silicon), macOS 15 (Intel)',
                'Linux и Windows, а также в Firefox и WebKit под Linux',
                'В установленном VSCodium на', 'runs/53138016244/job/164550119727">Linux</a>',
                'runs/53138016244/job/164550119961">Windows</a> отладчик прошёл по строкам 67, 71, 92, 93 и 92',
                'Запрошено 110 м, доступно 107,5 м, движений нет',
                'Клиент исходной платформы не запускали',
                'На первой остановке в строке 92 значения запросила программа проверки',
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
