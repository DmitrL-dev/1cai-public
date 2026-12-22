# Индекс одного снимка через Core

Ветка разработки. Модуль Rust загружается внутрь локального Core с ABI CPython
3.11. Он использует тот же [движок и формат кеша](../workbench-runtime/SEMANTIC.md),
что и отдельный клиент `rentgen-semantic`. Совместимый клиент остаётся доступен.
В опубликованный комплект новый модуль не входит.

## Границы доверия

- Администратор профиля выбирает установленный Core, путь к модулю, его SHA-256
  и отдельный закрытый каталог кеша. Храните их вне исходников и состояния
  проекта, в локальных папках с правом записи только у доверенного владельца.
  Используйте хеш из проверенной сборки. Загрузка нативной библиотеки исполняет
  код в процессе Core. Проверка файла перед импортом предполагает защищённое
  размещение модуля на время работы.
- Core проверяет `project:read`, находит точную запись каталога и открывает
  одну сессию проверки поколения. Из неё Rust получает все типизированные
  `SourceRef`, сверяет проект, снимок и хеш манифеста. За байтами обращается
  по исходной ссылке только для изменившихся модулей и форм. Размер и SHA-256
  проверяются перед разбором. Нет путей из MCP к файловой системе.
- Перед записью производного индекса Rust завершает сессию через её владельца.
  Ошибка проверки при закрытии отменяет и замену кеша, и выдачу. Права и
  запись каталога сверяются перед заменой и ответом. На транспортной границе
  права проверяются ещё раз после сериализации. При отказе после успешной
  замены производный файл может сохраниться. Кеш содержит имена и пути,
  поэтому защита каталога обязательна.
- Прогретое открытие проверяет всё поколение. На Windows Core удерживает
  дескрипторы, на Linux хранит проверенные копии байтов. `scanned` и `reused`
  считают только работу анализатора. Действуют пределы платформенного чтения,
  в том числе 30 секунд на сессию, и [лимиты индекса](../workbench-runtime/SEMANTIC.md#перезапуск-и-отказ).
  Поддерживаемые профили проверки — Windows x64 и экспериментальный Linux x86_64.
  Публичный маршрут macOS закрыт.

## Сборка и запуск CLI

На Windows в PowerShell из корня исходников используйте CPython 3.11 x64
и установленный Core из той же ревизии. Задайте `$python`, `$registry`,
`$projectId` и `$snapshotId` из доверенного профиля и `project-head`.
Для своей сборки выполните следующие команды в новом каталоге профиля.

~~~powershell
$env:PYO3_PYTHON = $python
$env:PYO3_BUILD_EXTENSION_MODULE = '1'
cargo +1.92.0 build --release --locked --manifest-path rust/semantic-core/Cargo.toml
if ($LASTEXITCODE) { throw 'Rust build failed' }
$root = Join-Path $env:LOCALAPPDATA 'Rentgen\SemanticDevelopment'
New-Item -ItemType Directory -Path $root -ErrorAction Stop | Out-Null
$cache = (New-Item -ItemType Directory -Path "$root\cache").FullName
$module = Join-Path $root '_rentgen_semantic.pyd'
Copy-Item 'rust/semantic-core/target/release/_rentgen_semantic.dll' $module
$sha = (Get-FileHash $module -Algorithm SHA256).Hash.ToLowerInvariant()
$common = @('--registry',$registry,'--project',$projectId,'--semantic-module',$module,'--semantic-sha256',$sha,'--semantic-cache',$cache)
& $python -I -B -X utf8 -m rentgen_core semantic-query @common --snapshot $snapshotId --query summary
& $python -I -B -X utf8 -m rentgen_core semantic-query @common --snapshot $snapshotId --query definitions --name Провести
~~~

На Linux задайте `PYO3_PYTHON` и `PYO3_BUILD_EXTENSION_MODULE=1` для той же
команды Cargo. Скопируйте `lib_rentgen_semantic.so` как `_rentgen_semantic.so`
в приватный каталог. Укажите также `--identity-profile` установленного профиля.
При заданном `CARGO_TARGET_DIR` берите файл из его подкаталога `release`.

Команда возвращает `result.semantic`. Параметры запросов совпадают у CLI и MCP.

| `query` | Дополнительные поля |
| --- | --- |
| `summary` | Без параметров |
| `definitions` | `name` |
| `module` | `path` в формате `слой/путь/Module.bsl` |
| `references` | `path` и `name` уникального объявления |
| `dynamic`, `handlers` | Без фильтра |

Для следующей страницы передайте `offset` из `next_offset`, сохраняя снимок
и запрос. Значение `null` завершает выдачу. На странице до 200 строк и до
512 КиБ данных строк. Кандидаты динамических вызовов остаются гипотезами.

## MCP и редактор

При установленном SDK запустите локальный stdio-сервер с явным выбором проекта.

~~~powershell
& $python -I -B -X utf8 -m rentgen_core.stdio_mcp @common --allow-tool rentgen_semantic_query
~~~

Инструмент требует `project_id`, `snapshot_id` и `query`. Он отсутствует
в стандартном каталоге. Клиенту недоступны настройки модуля, кеша и прав.
Для указанного запуска другие инструменты отключены.

Для Companion в доверенный `profile.json` добавьте поле `semantic` с ключами
`module`, `sha256` и `cache`. Значения совпадают с параметрами выше. Используйте
абсолютные пути Windows и хеш в нижнем регистре. Выберите команду
«Рентген: найти объявление, вызовы и обработчики». Переход работает в пределах
выбранного снимка. Редактор ещё раз читает точный исходник перед показом.
Для открываемого документа действует лимит Companion в 1 МиБ.

## Проверки

- `cargo +1.92.0 test --locked --manifest-path rust/workbench-runtime/Cargo.toml --all-targets`
- Укажите собранный модуль в `RENTGEN_SEMANTIC_MODULE`. Выполните
  `python -m pytest -q tests/unit/test_semantic_core.py tests/unit/test_generation_verification.py tests/unit/test_snapshot_diff_mcp.py`.
  Внутренние POSIX-тесты используют собственное поколение SQLite. На Windows
  для установки выполняется отдельная проверка через CI.
- `node --test integrations/vscode-rentgen/test/semantic.test.cjs integrations/vscode-rentgen/test/workbench-views.test.cjs`
- В `core-ci.yml` сценарий `native-editor-workbench` запускает установленный
  редактор, подтверждает первый поиск, восстановление и смену версии. Затем
  `examples/installed.rs` сравнивает клиент из `0c6b93d` с новым маршрутом на
  одном установленном Core. Шесть пар с чередованием порядка проходят через
  пустой кеш, повтор, новую версию одного модуля и её повтор. Каждый запуск
  получает собственный Windows Job. Измеряются время создания и выполнения
  процесса, число процессов и пиковая выделенная память всей группы. Отдельно
  установленный SDK читает индекс редактора. Любое различие ответов или образов
  между клиентами останавливает проверку. Открытие на пустом кеше индекса
  допускает прогретый файловый кеш ОС.
- В `portable-ci.yml` Linux CLI повторяет запросы после двух захватов, когда
  исходная рабочая директория и сканер уже убраны. Результаты относятся
  к синтетическим проектам. Квалификация поставки и настоящая 1С требуют
  отдельных испытаний.
