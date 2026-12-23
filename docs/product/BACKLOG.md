# Backlog полного финального релиза

[Дорожная карта](../../ROADMAP.md) · [Первый этап](WORKBENCH.md) · [Реестр](FULL-FINAL-PLAN.md#реестр-127-требований) · [Как помочь](../../CONTRIBUTING.md)

## Ближайшие зависимости

1. [Выбор слоя](THREE-WAY-UPDATES.md#перенос-между-слоями) при переносе
   модуля проверен через CLI и WASM. Для установленных редакторов
   добавлена история с 19 путями. Сверить 18 входов и 21 идентификатор.
   Затем проверить возврат в список с клавиатуры при открытой правке.
   [Повторные проверки каталога](INDEX-MEASUREMENTS.md#повторные-проверки-снимка-и-черновики) сверены
   на 512 файлах. В установленных Linux-профилях сопоставить сохранённые
   байты при двух выдачах доступа, четырёх отказах и повторе правки.
   Заново измерить чтение и создание черновика на 1 024 файлах. Отдельно
   повторить проверку при ограниченном вводе-выводе с прежним лимитом.
   На [`3e1f918`](INDEX-MEASUREMENTS.md#проверки-main-на-3e1f918) после установки
   проверены [переименование](THREE-WAY-UPDATES.md#поиск-перенесённого-модуля-по-uuid)
   и [описания XML и MDO](THREE-WAY-UPDATES.md#модули-изменённого-описания).
   Подтвердить источник поставки и нативное сравнение.
   Для [82 событий](INDEX-MEASUREMENTS.md#сверка-с-bsl-language-server)
   сверены локальные объявления, вызовы и возврат после отмены. Разобрать
   17 ссылок с `ЭтаФорма` и три обработчика ожидания на стенде. Проверить
   межмодульные ссылки, разные файловые системы и отзыв прав во всех адаптерах.
2. В [тестовом отчёте](INDEX-MEASUREMENTS.md#различение-одинаковых-сохранений)
   различаются два сохранения одинакового текста. Сопоставить операцию
   с фактическими файлами сборщика и запущенным артефактом.
3. В [записи сеанса](BREAKPOINTS.md) различаются запрос, подтверждённая
   позиция, отказ и устаревшая привязка. Подключить адаптер, проверить
   остановку, стек и смену версии в двух процессах. Нативное исполнение
   и применение к базе открыты до проверки на лицензированном стенде.

## История классификации

Дата исходной классификации: **16 октября 2026**, main после PR #104 `2d8254a`.
Частичный прогресс ниже актуализирован по интеграции PR #110, #112–#116
и завершению сохранённых блоков Git/Observer/уведомлений/three-way guards;
он не закрывает полные критерии реестра и не является новой публикацией.
Источник требований — [реестр 127 ID](FULL-FINAL-PLAN.md#реестр-127-требований);
этот документ не меняет их статусы и не закрывает ни одного критерия. Он фиксирует,
**чего не хватает** для каждой открытой строки, чтобы реализуемая часть шла в
обычный source+CI, а недостающее не выдавалось за готовность.

## Как выбирать следующую задачу

Начинать с [ближайших работ](../../ROADMAP.md#с-чего-начинаем-сейчас).
[Карта требований по этапам](FULL-FINAL-PLAN.md#требования-по-этапам)
показывает, в какой демонстрации проверяется результат. Здесь для каждого ID
указано, чего ещё не хватает. Класс зависимости не задаёт приоритет.

Пока нет стенда, на контрольном проекте проверяем поиск, чтение и состояние
редактора. Параллельно готовим примеры форм и расширений, проверки пересчёта
диагноза, профили исполнителей и восстановление прерванных операций.
При доступности стенда первым повторяем переход от выбранного исходника
к запущенному коду через Git и хранилище, затем проверяем отладчик и тесты.
Решения по оболочке, индексу, DAP и AI принимаем по
[одинаковым контрольным задачам](IDE-DEVELOPMENT-PLAN.md#потоки-разработки).

## Классы блокеров

| Класс | Чего не хватает | Что разблокирует |
| --- | --- | --- |
| `stand` | Лицензированный стенд 1С 8.3.27 / EDT 2026.1.3, собственные ИБ и хранилище | Доступ к стенду; native-gates исполняются на нём, обычный CI их не заменяет |
| `model` | Реальные запуски модели с бюджетом и независимой функциональной проверкой | Выделенный бюджет, выбранная модель и замороженный независимый набор задач |
| `human` | Участие людей: новый пользователь, клавиатура/доступность, независимый автор кейсов | Набор участников и протокол приёмки |
| `platform` | Целевая ОС/архитектура/железо вне Windows x64 и GNU/Linux x86_64 CI (macOS, arm64, minimum host, эталонное железо) | Решение о заявленных платформах и доступ к ним |
| `decision` | Решение владельца: архитектура оболочки/отладчика/AI, кто выдаёт approval, trust policy, роли, лицензия корпуса | Записанное решение (ADR), затем source+CI |
| `gated` | Выполнимо только после закрытия других gates | Закрытие перечисленных gates |
| `dev` | Только разработка в source+CI; ресурсов не хватает лишь по объёму очереди | Отдельный блок с тестами и CI |
| `pr84` | Отдельный draft #84 со своими gates | Решения и gates #84 |

`stand`/`model`/`human`/`platform`/`decision` не означают, что исходники пусты:
часть строк уже имеет код и обычные проверки. Строка закрывается только
полным критерием с квитанцией точного SHA.

## Реализовано в этом цикле

| ID | Что сделано | Что осталось |
| --- | --- | --- |
| `SNAP-DIFF-01` | [Exact-source CI `c2b6cd2`](evidence/development-ci-c2b6cd2-20261016.json): Linux pair, installed CLI/SDK, Windows regression | `platform`: minimum host, OS-wide airgap, macOS |
| `TEST-PROFILE-01`, `IDE-SC-20` (часть) | [TEST-RUN-QUAL-01](TEST-RUN-QUALIFICATION.md): повторная сверка retained YAxUnit artifacts в Core/CLI/Companion | `stand`: новые native pass/fail/crash/timeout/no-tests; `decision`: trusted executor attestation |
| `RELEASE-MILESTONE-01`, `RELEASE-DOC-SWEEP-01` (часть) | Один список допуска Core в Companion, проверка version claims, сборщик exact-commit CI evidence | Публикация milestone — действие владельца |
| `WORKFLOW-MIGRATION-01` (часть) | Контракты schema3→4: сохранность строк, откат на каждой границе, replay/conflict, отказы, подделка receipt; конкурентные state writers и Windows runner с читаемым/pinned backup, отказом на подмену | Полный crash/read-back критерий и точная поставочная приёмка остаются открытыми; source-тесты не подменяют её |
| `SNAP-PUB-01` (часть) | [Атрибуция точного locator](SNAPSHOT-PUBLICATION-ADR.md#read-only-generation-attribution-development-source) и [физическая проверка catalog-referenced поколения](SNAPSHOT-PUBLICATION-ADR.md#exact-generation-verification-development-source) через Core и Windows/Linux CLI; [installed CLI gate](SNAPSHOT-PUBLICATION-ADR.md#installed-cli-generation-diagnostics-development-gate) и [MCP transport/installed SDK gate](SNAPSHOT-PUBLICATION-ADR.md#mcp-generation-diagnostics-development-gate) для history/refusal/integrity; [реальный kill publisher](SNAPSHOT-PUBLICATION-ADR.md#abrupt-process-publication-recovery-development-source) на границах публикации, rollback/retry и точный replay после commit/later head, включая same-content reuse; добавлена [cooperative отмена Windows Core/MCP и installed SDK gate](SNAPSHOT-PUBLICATION-ADR.md#windows-cooperative-publication-cancellation-development-source) до write transaction с точным late-commit replay; добавлен [gate двух живых publisher-процессов](SNAPSHOT-PUBLICATION-ADR.md#two-live-publisher-processes-development-gate): exact replay, head/operation conflicts, оба порядка победителя и installed Windows/Linux CLI | Не определяется операция незарегистрированной попытки, её активность или состояние файлов; проверка зарегистрированного поколения не даёт cleanup lease. Lifecycle/exclusivity, kill внутри COMMIT/fsync, power-loss и полный критерий остаются открытыми. Каждая новая сборка требует собственных installed receipts; gate не квалифицирует выпуск |
| `GUI-IDE-BOUNDARY-01` | Статический guard: замыкание импортов GUI без IDE-модулей и закрытый набор read-only маршрутов | — |
| `PORT-GATE-01` (часть) | Раздел `components` в capability report; GUI проверяет его до чтения входов | `platform`: фактический отказ на macOS |
| `ANALYZER-01` (часть) | SARIF принимается только от заявленного анализатора и версии; unit-контракты BSL-LS проверяют unavailable/partial и точные source/candidate hashes | `decision`: Sonar/Vanessa; полная приёмка адаптеров остаётся отдельной |
| `OWNER-NOTIFY-01` (часть) | [Durable journal и явный foreground host](NOTIFICATION-DELIVERY.md) сохраняют backoff/unknown outcome, ограничивают циклы и восстанавливают принятый ack без resend; schema 2/3 factory связывает очередь с текущими правами и lifetime worker | `dev`: установленный SCM-сценарий доставки; `decision`: production endpoint/secret provisioning; source-контракты не подтверждают live endpoint, hard termination или power-loss |
| `IDE-SC-24` (часть) | Неизвестный исход [metadata](METADATA-LIVE-APPLY.md) и [BSL live-операции](PROPOSAL-LIVE-APPLY.md) сохраняет `live_source_written=null`. [Platform CLI](PROPOSAL-PLATFORM-CHECK.md) заранее выдаёт ID. Обрыв до запроса не вызывает повтор. В ветке [восстановление проверок](../../integrations/vscode-rentgen/README.md#прерывание-и-восстановление-в-рабочей-ветке) различает отмену до передачи команды, потерю ответа и поздний результат | `dev`. [Установленный BSL](INDEX-MEASUREMENTS.md#перелистывание-и-прерывание-в-ci) после запроса отмены восстановил неизвестный исход без новой отправки. Проверить остальные операции, нативную компиляцию и тесты. Для архивирования нужно доказательство отсутствия активного исполнителя. Полный критерий открыт |
| `PORT-RETAINED-01` (часть) | [Linux retained metadata navigation и source reads для ручных drafts](PORTABLE-CORE.md) используют проверенные POSIX sessions с повторной авторизацией и ограниченными входами | `platform`: macOS; остальные retained-потребители и полный cross-OS lifetime/security scope остаются открытыми |
| `IDE-SC-08`, `IDE-SC-09`, `IDE-SC-17` (часть) | Preview rename сохраняет посторонние UUID/name; BSL Problems указывают закреплённый analyzer profile без автоматических правок; синтетические preview/merge/workspace проверки сохраняют binary bytes | Полные IDE-сценарии переименования/диагностики и native MXL-печать остаются открытыми |
| `SNAP-OBS-02` (часть) | [Observer](OBSERVER.md) сохраняет пропуски и регрессии часов для CLI и capture-службы schema 1/3, включая перезапуск; kill-тесты покрывают открытые транзакции polling/report/findings | Kill во время самого COMMIT/fsync и полный lifecycle не квалифицированы; schema 2 без capture использует отдельный scheduler journal |
| `GIT-WATCH-01` (часть) | [Git tree binding](GIT-SNAPSHOT-EVIDENCE.md) сверяет captured bytes с regular blobs точного commit; included untracked/filter-transformed bytes отказывают, legacy evidence сохраняет прежний scope | Полнота всего repository tree и временная атомарность не доказаны; production qualification отдельная |
| `OWNER-STORE-01` (часть) | [Явная max-age policy](OWNER-REPORT-STORE.md) добавляет historical/freshness в read view библиотеки и Windows CLI/MCP, не меняя retained receipt | Полная установленная cross-platform приёмка остаётся открытой; новый выпуск и актуальность данных работающей 1С этим блоком не подтверждены |
| `UPDATE-SEMANTICS-01` (часть) | [Three-way guards](METADATA-THREE-WAY.md) запрещают UUID/type replacement, чужие owner namespaces и неизвестные XML/HTML Ext resources, включая unchanged; бинарные ресурсы сохраняют атомарные path-based правила | Поддержка остальных семантических scopes и native Designer/EDT приёмка остаются открытыми |

## Строки, требующие стенда 1С/EDT (`stand`)

`IDE-SC-01`, `IDE-SC-02`, `IDE-SC-03`, `IDE-SC-04`, `IDE-SC-05`, `IDE-SC-10`,
`IDE-SC-13`, `IDE-SC-14`, `IDE-SC-15`, `IDE-SC-16`, `IDE-SC-18`, `IDE-SC-19`,
`IDE-SC-21`, `IDE-GATE-01`, `IDE-VERSION-01`, `FINAL-NATIVE-01`, `FINAL-EDT-01`,
`FINAL-UPDATES-01`, `ROADMAP-06`, `NATIVE-FIXTURE-01`, `NATIVE-EXTEND-01`,
`EDT-PLAN-01`, `EDT-PLAN-02`, `EDT-DESIGN-01`, `CONFIG-MATRIX-01`,
`META-BUSINESS-01`, `EDT-PROFILE-01`, `EDT-COMMAND-01`, `SERVICE-NATIVE-01`,
`TEST-YAXUNIT-01`, `IDE-BACKEND-01`, `IDE-COVERAGE-01`, `PLATFORM-FINAL-01`,
`DIAG-NATIVE-01`, `DIAG-SOURCE-RUNTIME-01`, `OWNER-RUNTIME-01`.

Подготовка без стенда (fixtures, orchestration, отказ без платформы) допустима,
но ни одна из этих строк не закрывается обычным CI.

## Строки, требующие модели, людей или платформы

| ID | Класс | Чего не хватает |
| --- | --- | --- |
| `FINAL-AI-01`, `ROADMAP-02`, `DAILY-SEMANTIC-01`, `DAILY-RED-01` | `model` | Новый семантически верный результат модели с независимой проверкой; отрицательные записи сохраняются |
| `DAILY-NATIVE-01`, `DAILY-FROZEN-01` | `stand` + `model` | Реальный editor/model/1С сценарий; контракт frozen inputs уже есть |
| `IDE-AI-01`, `PERF-LOCAL-01`, `FINAL-DIAG-01`, `DIAG-INDEPENDENT-01`, `DIAG-DELIVERY-01` | `model` + `human` + `decision` | Сравнение ready-agent/Rust/hybrid на независимом holdout; план ставит host/delivery после A/B |
| `REPAIR-CONTRACT-01`, `EDITOR-REPAIR-01` | `model` + `human` | Положительный реальный repair; контракт парсера и recovery уже проверяются |
| `FINAL-ONBOARD-01`, `ROADMAP-01` | `human` | Замер первого результата нового пользователя и восстановления |
| `IDE-SC-23` | `human` + `model` | Solo/team и agent-off/on на настоящих людях и агенте |
| `FINAL-GUI-01`, `IDE-OS-01`, `IDE-SC-22`, `FINAL-DELIVERY-MATRIX-01` | `platform` + `human` | macOS/arm64 маршруты и GUI-приёмка; lifecycle-верификаторы Windows/Linux — `dev` |
| `EDITOR-CURRENT-01` | `gated` | Квитанция editor workbench на точных bytes milestone |
| `FINAL-PERF-01`, `ROADMAP-04` | `platform` + `decision` | Представительный корпус (лицензия) и эталонное железо; harness — `dev` |

## Строки, требующие решения владельца (`decision`)

| ID | Решение |
| --- | --- |
| `WORKFLOW-APPLY-01`, `META-GATE-01`, `META-LIVE-01` | **Security-relevant.** Кто выдаёт одноразовый approval live-записи (человек/агент) и schema 5 runs/approvals/effects. Сейчас live-записи доступны MCP-клиенту по умолчанию с `destructiveHint` и полагаются на approval клиента; `--allow-tool` сужает процесс, но не другие процессы того же OS-аккаунта |
| `WORKFLOW-DURABLE-01` | Schema 5 durable runs и profile revisions (часть ADR) — вместе с решением выше |
| `IDE-PERMISSION-01` | Модель ролей agent/manual и общая очередь операций |
| `IDE-SHELL-01`, `IDE-SC-11`, `IDE-SC-12`, `IDE-STATE-02` | Выбор оболочки (Theia/Companion) и DAP backend |
| `GIT-PRODUCTION-01`, `GIT-TRUST-01`, `SNAP-OBS-01`, `OBSERVER-SERVICE-01`, `SERVICE-INSTALL-01` | Production trust/ACL policy, подпись и native launcher службы |
| `FINAL-SPECTORN-01` | Включается ли защищённый маршрут Spectorn в продукт |
| `PORT-IDENTITY-01` | Политика явной передачи identity между машинами |
| `IDE-INDEX-01`, `IDE-SC-06`, `IDE-SC-07` | Представительный корпус и принятие BSL-LS как индекса; incremental index — `dev` |

## Отдельные зависимости (`pr84`, `gated`)

- `FINAL-SOURCE-01` — PR #84 остаётся draft; его lifecycle/full176/whole-process,
  source cohort и installed gates не обходятся.
- `FINAL-STABLE-CHANNEL-01` — по критерию реализуется после полной готовности;
  сейчас `verify_release_plan` намеренно не достигает stable.
- `FINAL-IDE-01` — после всех 24 IDE-сценариев.

## Очередь разработки (`dev`)

[Точка продолжения](CONTINUATION.md) ведёт результаты текущей ветки.
[Модуль Rust](../../rust/semantic-core/README.md) читает проверенные
исходники из одной сессии для индекса или сравнения модулей. Поиск по
описаниям хранит слои раздельно и отмечает неполный результат. Для текста
есть отдельный фильтр и счётчики по модулям для перехода на следующую
страницу. Проверяем все выдаваемые совпадения по исходным байтам. Сверяем
[замеры и все страницы](INDEX-MEASUREMENTS.md#постраничный-поиск), переход в редакторе и
выдачу установленного Core. На внутреннем прогоне POSIX сравнили время
жизни соединения, стоимость проверки поколения и отзыв прав. Нужны
проверки на независимых проектах и точных поставляемых артефактах.
В профиле разработки [сверка версий](../../rust/workbench-runtime/README.md#comparing-a-saved-revision)
связывает редактор и сохранённую ревизию с квитанциями сборки и применения.
Для [схемы 2](INDEX-MEASUREMENTS.md#квитанция-конкретной-ревизии) сверяем
также операцию сохранения и предложение, в том числе при повторении текста.
В тесте Core с двумя участниками проверены отзыв чтения между запросами,
отказ в выдаче подготовленного ответа и возврат доступа к тому же модулю.
В проверочном комплекте `b14b744` [подтверждены отказ и возврат доступа](INDEX-MEASUREMENTS.md#повторное-открытие-и-возврат-доступа)
при открытом документе. Сбой выбора вкладки в Theia на `5bad730` воспроизведён.
После [изменения порядка восстановления](INDEX-MEASUREMENTS.md#порядок-восстановления-вкладки)
на `82efa9b` в обеих оболочках проверены активный документ при третьем
открытии и повторный запрос ревизии. Остаётся отдельный отказ штатного
`workspaceState` Theia при немедленном рестарте.
Для [схемы 3](INDEX-MEASUREMENTS.md#состав-сохранённых-исходников) Rust
связывает сохранённый модуль с каталогом остальных файлов всех слоёв.
На `5bad730` [сверили состав](INDEX-MEASUREMENTS.md#проверка-состава-в-установленном-комплекте)
по исходным байтам. На `82efa9b` [подтверждено полное чтение](INDEX-MEASUREMENTS.md#сверка-байтов-в-установленном-комплекте)
в установленном комплекте. На `bc1b306` [проверен Windows-адаптер](INDEX-MEASUREMENTS.md#установленная-сверка-отчёта)
на синтетическом отчёте. В ветке [различаем сохранения одинакового текста](INDEX-MEASUREMENTS.md#различение-одинаковых-сохранений).
В установленном комплекте [сравнили оба формата](INDEX-MEASUREMENTS.md#проверка-возврата-в-редактор). Проверить
[два реальных запуска на стенде](PLATFORM-ACCEPTANCE.md#повторное-сохранение-одинакового-текста).
Открыты фактический артефакт сборщика, исполнитель и выбранная база.
Для модулей из поддерживаемых путей [сверяем UUID](INDEX-MEASUREMENTS.md#проверка-владельца-формы)
в выбранном слое по отдельным описаниям объекта и формы. [Установленный
редактор и MCP](INDEX-MEASUREMENTS.md#сверка-описаний-в-установленном-редакторе)
подтвердили связи в проверочном комплекте `146f9b8`.
В профиле разработки [объединены чтение и проверка описания](INDEX-MEASUREMENTS.md#совместное-чтение-модуля-и-описаний).
На `bb0d96d` [сверены установленные CLI, SDK и три чтения в одной сессии](INDEX-MEASUREMENTS.md#модуль-и-описание-в-установленном-комплекте).
В `durable-v1` есть [защита от перезаписи и сброса между окнами](INDEX-MEASUREMENTS.md#два-окна-и-сброс-выбора).
На [`ee7af05`](INDEX-MEASUREMENTS.md#версия-модуля-после-восстановления)
проверены обе фазы привязки версии в установленном редакторе.
В VSCodium прошли два окна и третье открытие. В Theia выбор восстановлен
в третьем процессе, но не пройдена проверка документа или фильтра.
На [`5eb23d1`](INDEX-MEASUREMENTS.md#подтверждение-активного-исходника-и-решения-bsl)
подтверждены активный документ и точная ссылка в обеих оболочках.
На `5c9f118` обе оболочки повторно прошли два окна с `durable-v1`.
На [`66924c2`](INDEX-MEASUREMENTS.md#проверка-возврата-в-редактор) после сбоя
в Theia обе оболочки подтвердили исходник при третьем запуске. Повторить
при разной нагрузке, с клавиатуры и при переключении окна пользователем.
Открыты изоляция разных учётных записей ОС, происхождение квитанций,
нативное чтение целевой базы и проверка запущенной версии.
Смена пути зависимости `workbench-index` меняла SHA-256. После фиксации
структуры рабочего пространства [совпали восемь сборок WASM](INDEX-MEASUREMENTS.md#повторяемость-сборки-wasm)
на macOS arm64. На `5bad730` и `82efa9b` сверили сборки по Git и модуль из VSIX
с установленным модулем Windows. Хеши на разных хостах различаются.
Для каждой платформы сохранять отдельную квитанцию.

Для трёхстороннего обновления BSL в ветке есть [сверка сохранённых версий
на уровне процедур и функций](BSL-THREE-WAY.md#saved-draft-preview).
Два ожидаемых сравнения воспроизводят один итог. Конфликт останавливает
построение результата для всего модуля. На `bd54338` проверили
[предпросмотр в установленном редакторе](INDEX-MEASUREMENTS.md#предпросмотр-bsl-в-установленном-редакторе).
Для [явных решений](BSL-THREE-WAY.md#explicit-conflict-decisions) добавлены
сверка исходного плана и повторное чтение после выбора. Установленная
команда прошла на `5eb23d1`. Нужна проверка диалога пользователем.
В профиле разработки [проверка предка Git](INDEX-MEASUREMENTS.md#проверка-локального-предка-git)
связывает сохранённые файлы двух снимков с коммитами, планом и выбором.
В [установленных CLI и Companion](INDEX-MEASUREMENTS.md#сверка-git-в-установленном-комплекте)
на `5c9f118` совпали выбор, предпросмотр и решение по конфликту.
В [локальных проверках](INDEX-MEASUREMENTS.md#три-коммита-и-черновик)
сверены единственный лучший общий предок и все отслеживаемые файлы
для случая одного сохранённого модуля. В [плане по трём снимкам](THREE-WAY-UPDATES.md#проверка-трёх-снимков-git)
можно просмотреть все изменённые пути. Открыты сопоставление объектов,
происхождение поставки, перенос в рабочую копию, нативное сравнение
и восстановление. [Покрытие на корпусе](INDEX-MEASUREMENTS.md#сравнение-тел-процедур-и-функций)
характеризует только распознавание границ.

Доступная очередь реализации и проверок без стенда включает
`SNAP-READ-01` (полный Windows suite и остальные потребители сессий),
`RUST-DELIVERY-01` (квитанция текущего HEAD и воспроизводимость WASM), `UPDATE-3WAY-01`,
`UPDATE-BSL-01`, `EDT-IDENTITY-01`, `META-WORKSPACE-01`,
`OWNER-REPORT-01`, `ROADMAP-03`,
`ROADMAP-05`, `ROADMAP-07`, `FINAL-PORTABLE-01`, `DIAG-CONTEXT-01`,
`DIAG-RECEIVER-01`, `DIAG-HOST-01`, `DIAG-PROTOCOL-01`, `DIAG-REVISION-01`,
`DIAG-CHECK-01`, `DIAG-CONTROLS-01`, `DIAG-FAIRNESS-01`, `RELEASE-POLICY-01`,
`IDE-STATE-01`. Benchmark harness для замеров тоже здесь: он требует
изменения workflow с проверкой `actionlint`.

## Закрытые компонентные записи

`COMPONENT-CI-19`, `COMPONENT-WIN-19`, `COMPONENT-LINUX-19`,
`COMPONENT-PUBLIC-19` и `HIST-NATIVE-20260915` сохраняют свой точный scope и не
переносятся на новые сборки.
