# Переносимое ядро: первый ограниченный срез

Source и CI/installation dev19 связаны с [Core qualification](../../releases/core/0.1.0.dev19/qualification.json);
публичные файлы и теги — с [квитанцией публикации](evidence/release-dev19-publication-20261015.json).

Этот ограниченный срез входит в опубликованный Core dev19. Для Linux x86_64
доступно [экспериментальное дополнение](https://github.com/DmitrL-dev/1cai-public/releases/tag/core-v0.1.0-dev19)
с wheel и Rust executable; MCP-зависимости, Go scanner и редактор в него не входят.
Полный Linux/macOS-продукт и Companion не приняты. Отдельные development offline CLI/MCP receipts описаны ниже. Windows retained-source, live-apply, process ownership и native
adapters сохраняют прежние границы. Полная перепись и новый LLM runtime не нужны
для описанного ниже state/history среза. Уже реализованный экспериментальный
[Rust ZIP input core](RUST-INPUT-CORE.md) описан отдельно: у него собственные
Linux byte/session contracts и ограничения.

## Что входит в опубликованный dev19 на Linux

`rentgen capabilities` возвращает JSON с `contract_version: 1`, `platform` и
матрицей `os-adapter-support`. Это проверка реализации OS adapter, не выдача прав
и не обещание наличия установленного native runtime. Membership, текущие
permissions, schema и ограничения входных/выходных данных проверяются отдельно.
В development-исходниках после dev19 отчёт также содержит `components`: явную
поддержку `local_gui` (только Linux), `observer_service`, `native_execution` и
`companion_editor` (только Windows) с причиной отказа. Локальный GUI проверяет
этот же статус до чтения входов; остальные точки входа сохраняют свои прежние
коды отказа до побочных эффектов.

- Явный bootstrap локальной identity и нового registry/project.
- Чтение project list/head, layers, publication receipt, membership list/receipt.
- В рабочей ветке `project.membership.write` допускает в Linux и Windows две
  команды CLI, `membership-set` и `membership-revoke`. Группа
  `state.administration.write` остаётся в матрице для прежних клиентов
  Windows. В Linux её остальные команды закрыты. MCP не выдаёт инструментов
  для изменения прав.
- В development-исходниках после dev19 CLI `generation-attribution` проверяет
  ссылку на один точный locator в каталоге проекта и возвращает согласованные
  head/latest receipt. [Границы атрибуции](SNAPSHOT-PUBLICATION-ADR.md#read-only-generation-attribution-development-source):
  файлы не читаются, `unreferenced_at_read` не разрешает удаление; новой
  installed qualification или публикации этим source-контрактом не заявлено.
- Отдельная development-группа `snapshot.generation.verify` допускает Windows/Linux
  CLI `generation-verify`: [ограниченная физическая проверка](SNAPSHOT-PUBLICATION-ADR.md#exact-generation-verification-development-source)
  одного catalog-referenced locator, включая историю и legacy hash. Хеши, graph и
  inventory проверяются без live source; результат не даёт cleanup lease. macOS и
  новая installed qualification этим контрактом не допускаются.
  Отдельный [installed CLI gate](SNAPSHOT-PUBLICATION-ADR.md#installed-cli-generation-diagnostics-development-gate)
  проверяет эти две команды на Windows kit и Linux wheel: historical/current,
  unreferenced и семь повреждений с восстановлением. Приёмка каждой сборки требует
  её собственных `generation_diagnostics` receipts; настройка gate не является выпуском.
  Development MCP добавляет `rentgen_generation_attribution` и
  `rentgen_generation_verify` с защитой финального ответа и лимитом 128 KiB.
  [Installed SDK gate](SNAPSHOT-PUBLICATION-ADR.md#mcp-generation-diagnostics-development-gate)
  повторяет диагностический сценарий на Windows kit и owned Linux CPython 3.11;
  отдельные `mcp_generations` receipts обязательны для каждой принятой сборки.
  Linux 3.12 CLI gate не является SDK-приёмкой.
- Чтение существующих shared drafts: get/list/history/receipt; MCP также умеет
  bounded `rentgen_draft_read`, включая UTF-8. Это чтение сохранённого state,
  не доказательство доступности или проверки прежних snapshot/source files.
- Ручное авторство черновиков в development-исходниках после dev19 (группа
  `draft.authoring`): `proposal-create`, `proposal-diff`, `draft-start`, `draft-save`,
  `draft-edit` и MCP `rentgen_proposal_create` / `rentgen_draft_start` / `_save` /
  `_edit`. Исходный модуль читается через свежую проверенную POSIX retained session
  с целью `proposal-source`; запись идёт только в историю черновиков state.
  Live-запись, archive/restore, BSL-проверка и native остаются Windows-only.
  Linux CI отдельно запускает CLI/SDK-контракт на настоящем owned capture:
  общая история, повтор operation ID, отказ устаревшей ревизии и неизменность
  live-файлов и project head. Отчёт `linux-draft-contracts.xml` относится к
  checkout-коду; он не заменяет installed/offline приёмку новой поставки.
- Существующие `metadata-materialize`, `edt-attribute-plan`, `edt-inventory-plan`
  по явно переданным JSON/byte inputs, с прежними bounds и reauthorization.
  Они возвращают план или summary, не применяют изменения к исходникам.
- Настоящий stdio MCP стартует на Linux с локальным profile. `tools/list`
  показывает только инструменты с поддерживаемым OS контрактом в startup scope.
  В unscoped сервере `rentgen_capabilities` отдаёт ту же матрицу поддержки.

В опубликованном dev19 на Linux capture, retained snapshot/graph access,
создание/изменение черновиков, workspace mutation, live apply/undo/recovery/status,
native execution, diagnostics и непроверенные state writes возвращают
`CAPABILITY_UNAVAILABLE`. CLI делает это
до identity, registry, payload и source IO. MCP делает это после ограниченной
проверки DTO/scope, до runtime dispatch. Прямая попытка вызвать скрытый инструмент
также отклоняется. Новая команда без явного capability mapping закрыта по умолчанию.

На macOS доступна только матрица capabilities: identity adapter и полный workflow
ещё требуют отдельной реализации и native приёмки. POSIX file descriptor не
объявляется эквивалентом Windows deny-write/deny-delete retained handle.

## Windows/Linux: два publisher-процесса в development

Новый [gate двух живых publisher-процессов](SNAPSHOT-PUBLICATION-ADR.md#two-live-publisher-processes-development-gate)
проверяет replay одной операции, `HEAD_CONFLICT` разных операций и
`OPERATION_CONFLICT` разного содержимого одной операции, с обоими порядками
победителя. Проверяются единая публикация, неизменность retained attempts и replay
после следующего head без live source или настроенного scanner. Gate включён в
native source suite и installed Windows/Linux CLI; каждой сборке нужна собственная
квитанция. Барьер находится до write transaction, записи выполняются последовательно:
это не проверка одновременного COMMIT, cleanup lease, power-loss или стенда с платформой и EDT.

## Windows: cooperative отмена публикации в development

После dev19 Windows Core и MCP проверяют отмену между фазами capture/build/
validation и непосредственно перед write transaction. Синхронная фаза сначала
завершается; активный scanner этим контрактом не прерывается. Отмена до commit
оставляет незарегистрированную попытку и закрывает handles; поздняя отмена может
уступить commit. Повтор точной операции возвращает durable receipt даже после
смены head и удаления live source. Подробности и отдельный installed SDK gate —
[Windows publication cancellation](SNAPSHOT-PUBLICATION-ADR.md#windows-cooperative-publication-cancellation-development-source).
Это development-контракт с обязательной квитанцией каждой сборки, без нового
выпуска, cleanup lease или расширения поддержки macOS, платформы и EDT.

## Linux capture и чтение снимков

Ограниченный маршрут проверен на [PR #102, HEAD `366db69`](evidence/development-ci-366db69-20261016.json):
actual Linux scanner/kernel/ACL, publication/history/replay, installed CLI из wheel
и отдельно source SDK MCP. В Linux lanes 3.11/3.12 прошли по 4441 tests / 975 skips,
44 actual Linux cases, включая 2 source SDK cases; installed CLI — 45 вызовов, 42 success и
3 ожидаемых отказа. Windows regression и editor/GUI сохраняют свой scope в записи.

PR слит в main `2e2dd4f` с тем же деревом `32454b3da4a1fb6cbfc373a2b0c225bbb657bcd1`.
Fresh main push CI — отдельная проверка; PR receipt её не заменяет. Этот capture
не входит в опубликованный dev19. Source SDK и installed CLI не квалифицируют
следующий offline installed SDK-комплект; он требует собственной проверенной
`acceptance.json` с точными source/bytes bindings.

Целевой сценарий — GNU/Linux amd64, новый private project и его default base layer:
сохранить исходники и статический граф, перечитать их в свежем процессе, сохранить
следующую версию и прочитать предыдущую. В исходниках связаны:

- [Private state bootstrap](../../rentgen_core/PRIVATE-STATE-BOOTSTRAP.md) и
  [POSIX LiveTree](../../rentgen_core/POSIX-LIVE-TREE.md): private descriptor ownership,
  bounded копирование и повторные проверки источников.
- [Fixed Go scanner owner](../../rentgen_core/LINUX-SCANNER-OWNER.md): exact SHA-256,
  статический CGO-disabled ELF amd64, sealed image, ограниченные pipes и owned process.
- [Graph bundle](../../rentgen_graph/POSIX-GRAPH-BUNDLE.md) и
  [complete generation](../../rentgen_core/POSIX-GENERATION-OWNER.md): проверенные bytes,
  actual SQLite, final manifest last; source/generation owners успешно закрываются
  до короткой publication transaction.
- [Capture backend](../../rentgen_core/LINUX-CAPTURE-BACKEND.md): catalog/head/receipt CAS,
  recovery durable receipt и точный replay без повторного source/scanner IO.
- [Read facade](../../rentgen_core/POSIX-SNAPSHOT-FACADE.md): `source-list`, `source-read`,
  `graph-resolve` и `impact` из catalogued snapshot, с проверкой bytes и прав вокруг
  каждого чтения. Старые снимки читаются независимо от текущего live source.
  Для CLI и MCP с закреплённым модулем разработки доступен
  [один сеанс проверки на запрос файла или списка](../../rust/semantic-core/README.md#один-сеанс-для-файла-или-списка).
  [Отдельный опыт с установленным SDK](../../scripts/verification/installed_source_queries.py)
  использует модуль, проверенный по хешу после сборки. Этот файл остаётся
  за пределами архива автономной установки.

CLI `capture --scanner <absolute-executable> --scanner-sha256 <trusted-sha256>`
требует заранее доверенные executable bytes. MCP получает те же параметры только
как startup options сервера; request не выбирает executable или его hash.
`--operation-id` и исходный `--expected-head-json` связывают повтор операции с её
квитанцией. При точном replay scanner может отсутствовать. Отмена проверяется вне
write transaction; если короткий commit уже выиграл гонку, исход восстанавливается
по durable receipt, а не объявляется отменённым задним числом.

Для сборки разработки Linux x64 команда `capture` дополнительно принимает
пару `--semantic-module /absolute/_rentgen_semantic.so --semantic-sha256 HASH`.
Модуль и доверенный хеш поставляются отдельно. Подключать его можно только
по решению оператора. В режиме WAL [одно соединение](../../rentgen_core/LINUX-CAPTURE-BACKEND.md#optional-rust-reader-for-linux-x64-development-captures)
служит до конца сборки снимка. Каждая проверка читает состояние проекта
заново. Перед публикацией соединение закрывается. Ошибка при закрытии
останавливает публикацию. Для [MCP](CORE-MCP.md#development-capture-checkpoints-on-linux)
требуются отдельный процесс, явный список инструментов и один проект.
При запуске без этих настроек прежний режим сохраняется.

Capability contract остаётся v1. Новый узкий alias `snapshot.source.read` и
`source.capture` допускают только этот source/graph маршрут на Linux. Старая
широкая группа `snapshot.retained.read` сохраняет Windows-совместимость и остаётся
закрытой на Linux. Snapshot diff и metadata navigation допускаются позже отдельными
узкими группами `snapshot.compare.read` и `snapshot.metadata.read`; создание/редактирование
черновиков, native execution, live writes и macOS этим блоком не допускаются.

Default capture limits: **64 МиБ всех исходников, 16 МиБ на файл, 4096 записей**,
120 секунд на операцию и более короткие фазовые limits. Это ограниченный срез,
не квалификация максимальных 1 ГиБ / 64 МиБ / 100 000 файлов внутренних adapters
или всего B07. Image/descriptor budgets не являются hard process RSS cap.
Private paths и повторные проверки не доказывают filesystem-wide atomicity или
защиту от hostile кода того же OS account. Source-copy staging attempts остаются
orphans; complete generation получает catalog/head/receipt только после успешного
CAS. Неопубликованные попытки сохраняются; автоматическая очистка и repair
permissions отсутствуют.

Локальные POSIX/SQLite controls и cross-compilation на macOS подтверждают только
свой scope. Actual Linux/source SDK, installed CLI и Windows regression отдельно
приняты для указанного PR source `366db69`; следующие source/bytes и fresh main
push требуют своих проверок. Offline installed SDK closure, весь Linux/macOS
продукт, проверка на платформе и в EDT и финальный релиз остаются открытыми.

## Повторное чтение из CLI и MCP в разработке

В Linux можно [подключить модуль Rust](../../rust/semantic-core/README.md#чтение-исходника-и-сохранение-черновика-на-linux)
для списка, чтения по ссылке или пути и работы с сохранённым снимком
при создании, правке и записи черновика. В [MCP](CORE-MCP.md#development-snapshot-reads-on-linux)
настройка принадлежит администратору профиля. Вызов клиента не может
подставить путь к библиотеке. В Windows сохраняется обычный маршрут.

Установочная проверка в CI запускает команды после удаления живого
дерева из рабочего пути. Профиль читателя должен дважды получить те же
байты при выданном доступе и четырежды получить отказ для обеих команд
в отсутствие доступа, в том числе после повтора старой квитанции.
Оба профиля работают под одним UID. Владелец тестового проекта проверяет
отказ при неверном SHA-256, отдельные черновики для пошаговой правки
и полной замены, повтор операции и повторное чтение версий 1, 2 и 1.
Для проверки комплекта нужны хеши из сохранённых входов.
[Локальные замеры](INDEX-MEASUREMENTS.md#повторные-проверки-снимка-и-черновики)
отделены от проверки установленной сборки.

## Кандидат Linux CLI/MCP offline-комплекта

В исходниках подготовлен отдельный профиль `owned-linux-cli-mcp-py311-x86_64-v1`;
это не опубликованное dev19-дополнение и не принятие всего Linux-продукта.
[Exporter и точные команды](../../scripts/release/OWNED-LINUX-KIT.md) связывают
source commit/tree, Core wheel, static Go scanner, прежний Rust helper и лицензии.
[Linux SDK lock](../../requirements/locks/LINUX-MCP-LOCK.md) сохраняет 29 оригинальных
wheels для официального MCP SDK 1.30.0. Interpreter и OS libraries не поставляются.

Target этого комплекта — **CPython 3.11.15 / GNU/Linux x86_64**, glibc ≥ 2.34,
kernel ≥ 5.9, `libgcc_s.so.1`, memfd seals и `/proc/self/fd`. Python 3.12 остаётся
source/CLI CI target, без квалифицированного offline SDK closure. Windows lock
не используется как Linux wheelhouse; optional MCP CLI extras не включены.

Generated `INSTALL.md` устанавливает только локальные hash-locked wheels и Core,
затем выполняет `pip check`. Отдельный `verify_owned_linux_delivery.py` предназначен
для фактической проверки извлечённых финальных bytes: свежие installed CLI и
официальный SDK stdio, default-base capture, source/graph/history, receipt replay
и контролируемая отмена до CAS с cleanup. Поздняя отмена по-прежнему может уступить
commit; отсутствие публикации в контролируемом pre-CAS сценарии не даёт общего rollback.

Actual offline SDK install/acceptance фиксируется отдельной `acceptance.json`;
проверяйте её точные source/bytes bindings по
[контракту комплекта](../../scripts/release/OWNED-LINUX-KIT.md#qualification-still-required).
[PR #103 `c9cb31e`](evidence/development-ci-c9cb31e-20261016.json) и независимо
[fresh main `8e7346e`](evidence/development-ci-8e7346e-20261016.json)
прошли этот ограниченный синтетический actual CLI/SDK-сценарий. Original API
hash/size проверены до guarded extraction; четыре публичных файла комплекта,
все 152 product files и 29 SDK wheels связаны с точными исходниками.
Установленный SDK inventory: 30 distributions / 1082 RECORD payload files,
четыре native extension imports; это bound CI observation, не полная публичная
копия установленного venv. Source SDK cases учитываются отдельно.

Observed target — CPython 3.11.15, glibc 2.39, kernel 6.17 на x86_64.
Проверка не квалифицирует нижние заявленные версии glibc/kernel, OS-wide airgap,
производительность или Python 3.12 offline SDK closure. Новая сборка требует
своих final archive/manifest hashes и actual target execution; её manifest
сохраняет `accepted:false`, `published:false`, `candidate:true` и
`linux_installed_cli_mcp_qualified:false`. Отдельный положительный CI receipt
имеет только свой scope и не изменяет authority этих flags.
Metadata/drafts/live/native, Companion, macOS, AI и полный B07 не приняты.

## Source-контракт SNAP-DIFF-01

[Ограниченное сравнение снимков](SNAPSHOT-DIFF.md) реализовано отдельно от
принятого capture/kit среза. Linux CLI `snapshot-diff` и MCP `rentgen_snapshot_diff`
сравнивают ordered catalog pair с ранним общим POSIX budget:
512 МиБ bounded read allowance, включая grow/probe; 8 ГиБ conservative image
accounting, не hard RSS; 40 000 source entries, 1 200 000 inventory items,
128 МиБ graph row allowance и 20 млн graph VM allowance с консервативными
reservations/precharges; state/catalog SQLite исключены. Далее — 8192 held
descriptors, 32 cursors и исходный
30-секундный deadline. Per-session limits действуют дополнительно.

Страница содержит не более 100 записей и 1 МиБ JSON; полный MCP wire message
ограничен 2 МиБ вместе с request ID, newline, emitted metadata и двумя представлениями
JSON; private authorization scope удаляется до выдачи. Это retained POSIX/graph
accounting, не whole-process/RSS или physical disk IO cap. Оба owner должны успешно закрыться; выдача повторно проверяет pair,
catalog, permissions и исходный deadline. Потеря/расхождение representations
или metadata даёт отказ. Windows CLI сохраняет legacy contract; новый Windows
MCP использует общий deadline/output guard и прежние per-session resources.
Public macOS не допущен. Точные команды, cursor и границы — в контракте.

Новая source-сборка требует отдельных actual Linux pair controls, installed
CLI/официального SDK scenarios и Windows regression receipts. Положительные
`c9` / `8e` этот diff не содержат и не квалифицируют; для `c2b6cd2` такие
receipts получены ([квитанция](evidence/development-ci-c2b6cd2-20261016.json)).

## Local ownership, не новый IAM

Windows principal по-прежнему берётся из process token и имеет прежний формат
`windows-sid:...`; Linux profile не заменяет Windows SID.

Linux использует отдельный постоянный **local-account profile**. Случайный UUID
задаёт namespace установки, а effective OS UID проверяется вместе с владельцем
файла. Principal имеет форму `linux-local:<uuid>:uid:<uid>` с authority `local_os`.
Boot ID, namespace inode, имя пользователя, `USER`, `HOME` и machine-id в этот
идентификатор не входят. Поэтому reboot и пересоздание контейнера не меняют
identity, если сохранены profile, его filesystem ownership и числовой UID.

Это локальная метка владения, **не криптографическая аутентификация между
пользователями/хостами и не защита от клонирования**. Граница доверия исключает
hostile code того же OS account, root, изменение project DB и подмену trusted
startup configuration. UUID не является bearer token и не выдаёт permissions
сам по себе. Новая установка создаёт новый namespace. Копирование только project
state не назначает владельца. Копирование самого profile намеренно переносит
метку той же установки; не раздавайте его как часть проектных артефактов.
Автоматического импорта Windows memberships или назначения владельца нет.

Для изменения прав нужны действующий администратор и схема состояния
3 или 4. Действующий профиль выбирается при запуске CLI. В
`--principal-json` передают только `id` и `authority` целевого участника.
Для `membership-set` файл `--permissions-json` содержит массив разрешений
с `project:read`. При изменении укажите `--expected-revision` из
`membership-list` и новый UUID в `--operation-id`. При потере ответа
сверьте `membership-receipt` с исходным UUID. Повтор с теми же аргументами
возвращает старую квитанцию даже после отзыва прав. Текущий доступ
проверяют повторным чтением. Администратор не может отозвать собственный
доступ.

В [проверке установленного CLI](../../rust/workbench-runtime/examples/paired_sources/access.rs)
оба профиля принадлежат одному UID. В отдельном синтетическом проекте
после перемещения исходников и сканера проверяются модуль и черновик до
выдачи чтения, после отзыва, повтора старого запроса и новой выдачи.
Завершает проверку повторный отзыв. Установочный тест SDK отдельно читает
исходник, связи и влияние в одной сессии через отзыв и возврат прав.
В нём администратор меняет доступ через библиотеку Core. Для проверки
изоляции профилей разных учётных записей проведено отдельное испытание.

### Два пользователя Linux

На [`e93ede0`, Linux с Python 3.11](https://github.com/DmitrL-dev/1cai-public/actions/runs/51539878686/job/159285962782)
прошёл [опыт на Rust](../../rust/workbench-runtime/examples/profile_pair.rs)
с двумя числовыми UID. Каждый вызов запускает установленный CLI в новом
контейнере без сети. Обеим учётным записям доступны один временный том
и одна установка только для чтения. Готовность проверяем по четырём условиям.

1. Без явного создания профиль не появляется.
2. Оба профиля получают разные идентификаторы с фактическими UID.
3. Для второго UID чтение и повторная инициализация первого профиля
   отклоняются. В обратном направлении действует та же проверка.
4. Повторная инициализация своего профиля не меняет владельца. После
   перезапуска оба исходных идентификатора сохраняются.

В [отчёте](evidence/installed-linux-e93ede0.json) по 14 запускам указаны
только результат, количество проверок и привязки к сборке. Обе пары отказов
для чужого профиля подтверждены. После проверок обе учётные записи
открыли собственные профили с исходными идентификаторами.
Этот опыт не проверяет совместное открытие одного проекта разными UID.
Такую проверку нужно провести отдельно с правами проекта и доступом к файлам.

### Хранение локального профиля

Profile должен находиться вне исходников, project state и полученного от других
проектного контента. `--identity-profile` — trusted startup option CLI/MCP, а не
поле protocol request. Без него используется `.local/state/rentgen/local-identity/identity.json`
в home, полученном из OS password database через `pwd.getpwuid`, не из `HOME`.
Обычное чтение не создаёт profile: bootstrap всегда явный.

- Финальный parent directory: текущий UID, режим `0700`, не symlink.
- Profile: regular file текущего UID, режим `0600`, ровно одна hardlink,
  canonical schema-1 JSON не более 1024 байт; UID и UUID проверяются.
- Parent удерживается открытым; файл открывается относительно его descriptor с
  `O_NOFOLLOW`. FIFO/special files и небезопасные permissions отклоняются.
- Bootstrap пишет временный файл, делает fsync и атомарно публикует через Linux
  `renameat2(RENAME_NOREPLACE)`. Нет fallback на небезопасное overwrite. Нужны
  поддержка renameat2 libc/kernel и private local filesystem с directory fsync.
- Конкурирующие bootstrap вызовы не перезаписывают выигравший namespace.
  При потере ответа после publication сначала вызовите `identity`: существующий
  profile читается, а повторный `identity-init` не заменит его. После kill до
  publication может остаться закрытый временный файл; он не используется как
  identity и новый bootstrap может создать свой. Не удаляйте неизвестные файлы
  автоматически. После power loss гарантия хранения зависит от filesystem fsync.

Если изменился UID или profile утерян, доступ закрывается. Нужны сохранённая
правильная локальная identity либо отдельный явный процесс административного
переноса. Core не исправляет ownership/permissions и не редактирует старые
memberships самостоятельно.

## Синтетический запуск из исходников

Пример использует новые тестовые directories. Не подставляйте production state
для bootstrap. Python должен запускаться из checkout или установленного
wheel; MCP требует optional dependency `mcp`.

```sh
python -m rentgen_core capabilities
python -m rentgen_core identity-init --identity-profile ./demo-account/identity.json
python -m rentgen_core identity --identity-profile ./demo-account/identity.json
mkdir demo-source
python -m rentgen_core registry-init --registry ./demo-registry.sqlite3 \
  --identity-profile ./demo-account/identity.json
python -m rentgen_core project-register --registry ./demo-registry.sqlite3 \
  --identity-profile ./demo-account/identity.json \
  --source-root ./demo-source --state-root ./demo-state --name "Portable demo"
python -m rentgen_core project-list --registry ./demo-registry.sqlite3 \
  --identity-profile ./demo-account/identity.json
python -m rentgen_core project-head --registry ./demo-registry.sqlite3 \
  --identity-profile ./demo-account/identity.json --project <returned-project-uuid>
python -m rentgen_core.stdio_mcp --registry ./demo-registry.sqlite3 \
  --identity-profile ./demo-account/identity.json
```

MCP — JSON-RPC over stdio; последнюю команду запускает MCP client. В project-scoped
server глобальный capability tool, как и project-list, не рекламируется: для
матрицы используйте CLI. Полученный пустой проект не имеет snapshot и draft;
bootstrap не запускает capture скрыто.

В ветке разработки при регистрации нового проекта доступен параметр
`--source-format designer_xml` или `--source-format edt`. Эта декларация
касается первого слоя `base` с корнем `.` и ревизией 1. Без неё сохраняется
`unknown`. Параметр не меняет зарегистрированные проекты, старые снимки
и доступность `layers-set`. Для сверки UUID модуля дополнительно нужны
подходящие описания в сохранённом снимке и [закреплённый модуль
Rust](../../rust/semantic-core/README.md#модуль-и-описание-за-один-запрос).

## Проверка и границы доказательств

`tests/unit/test_portable_local_workflow.py` проверяет настоящие Linux CLI/MCP
subprocesses без подмены identity: bootstrap, state reads, historical drafts,
planner, membership denial/revocation, capability rejection, concurrent identity
creation и прерывание сразу после atomic publication. Исторические draft rows
создаются явно как synthetic schema-valid fixtures: это не принятие Linux capture.
Три существующих planner CLI suite теперь выполняются и на Linux, включая
revocation/error-output проверки. Mocked Windows dispatch tests явно выбирают
Windows capability contract и не выдаются за Linux live-apply приёмку.

Полный старый Windows-oriented unit suite на Linux имеет отдельные известные
platform/runtime failures. Сравнение с неизменённым baseline необходимо: нельзя
объявлять полный suite зелёным по одному целевому набору. Исполнение на платформе, macOS, квалификация нового capture/retained-reader блока, native tools,
Linux Companion и полный Linux offline-kit остаются отдельными этапами. Более
поздний Windows editor API main CI не квалифицирует Linux Companion или исполнение на платформе.
