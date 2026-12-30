# Metadata из опубликованного снимка

Reader `designer_xml_v1` читает Designer XML, а профиль `edt_mdo_v1` —
ограниченный EDT `.mdo` из одного pinned `ProjectContext`. Живой source root,
cwd, environment, default configuration, legacy `metadata_graph` и кэш не
используются. Модуль зависит только от stdlib и `rentgen_core`. HTTP/stdio
composition и перевод остальных enrichers имеют отдельную приёмку.

## API

```python
from rentgen_core.metadata import (
    MetadataLimits, metadata_summary, search_metadata, get_metadata_object,
)

summary = metadata_summary(ctx, layer_id=None)
matches = search_metadata(
    ctx, "Заказ", metadata_type="Document", layer_id=None, limit=30,
)
detail = get_metadata_object(
    ctx, layer_id="base", relative_path="Documents/Заказ.xml",
)
```

`ctx` должен содержать опубликованный `SnapshotRef` и source capability,
полученные от resolver. Каждый use case проверяет `project:read` до inventory,
читает **исторические** слои через `tx.get_snapshot_layers(ctx.snapshot.snapshot_id)`
и ещё раз проверяет доступ перед возвратом. Каждое чтение capability самостоятельно
повторяет актуальную авторизацию. Смена текущей source configuration не изменяет
дескрипторы старого снимка. Ошибка авторизации проходит без добавления source paths.

Единственный ключ object — пара `layer_id` и полного `relative_path`.
Имя, текст UUID, `Type.Name`, basename и путь другого слоя не служат aliases.
Одинаковые XML UUID/имена/пути в base и упорядоченных extensions остаются
разными объектами. `observed_uuid` имеет статус `unverified`; canonical identity
не вычисляется и не подтверждается. Строковые XML references остаются `unresolved`.

Результаты — JSON-compatible dictionaries. Общие поля:

| Поле | Смысл |
|---|---|
| `snapshot` | Полный exact SnapshotRef: project, snapshot, manifest hash |
| `parser` | `designer_xml_v1` сохраняется для совместимости; фактические профили перечислены в `parser_profiles` и `format_decision.detected` |
| `parser_profiles` | `designer_xml_v1` и/или `edt_mdo_v1` для реально выбранных слоёв |
| `identity_status` | `source_path_only` |
| `layers` | Исторические descriptors в порядке ordinal; явные status/completeness/format decision |
| `evidence_schema` | `metadata_scan_v2`: явная версия представления evidence |
| `source_refs_scope` | `returned_values_and_format_witnesses` |
| `source_refs` | Проверенные refs возвращаемых значений и ограниченных format witnesses; не перечень всех просмотренных файлов |
| `validation_summary` | Отдельные сведения о полной проверке generation и фактическом metadata scan |
| `truncated` | Результат содержит ограниченные коллекции; полные totals отдельно |
| `completeness` | Область покрытия. Полный анализ семантики конфигурации не гарантируется |

## CLI навигации в текущей разработке

В текущих исходниках добавлены `metadata-summary`, `metadata-search` и
`metadata-object`. Это ещё не новая опубликованная поставка: принятый Core
0.1.0.dev19 этих команд не содержит. Поддержку установленного ядра определяют
через `capabilities`: отчёт должен иметь `contract_version: 1` и
`scope="os-adapter-support"`, а `snapshot.retained.read` — `supported=true`
и все три операции в списке `operations`.
В development-исходниках после dev19 те же три операции входят и в отдельную
группу `snapshot.metadata.read`. На Linux они читают сохранённый снимок через
свежую проверенную POSIX retained session с её ограничениями и повторной
проверкой прав; каждая операция открывает ровно одну сессию. Остальные прежние
потребители без разрешённого назначения (platform, metadata-plan, diff) на POSIX
получают отказ до чтения. Работа с черновиками использует собственное назначение
`proposal-source`. Linux-клиент проверяет поддержку по группе
`snapshot.metadata.read`; Companion остаётся Windows-only. macOS закрыт.

```powershell
python -I -m rentgen_core metadata-summary --registry C:\Rentgen\registry --project PROJECT_UUID --snapshot SNAPSHOT_SHA256
python -I -m rentgen_core metadata-search --registry C:\Rentgen\registry --project PROJECT_UUID --snapshot SNAPSHOT_SHA256 --query "Заказ" --type Document --limit 100
python -I -m rentgen_core metadata-object --registry C:\Rentgen\registry --project PROJECT_UUID --snapshot SNAPSHOT_SHA256 --layer base --path "Documents/Заказ.xml"
```

`--snapshot` обязателен: CLI не подставляет текущий head. `--layer` можно
указать в summary/search, а для object он обязателен. Имена/UUID из preview
не служат селекторами: `--path` берут из выданного `SourceRef` того же слоя.
Команды возвращают прежние metadata-поля с дополнительным `schema: 1` внутри
`result`; сведения о неполноте и ограничении коллекций сохраняются.
Ответ ограничен 2 МиБ UTF-8 целиком. Текущий `project:read` повторно проверяется
после материализации и сериализации, до выдачи ответа; частичного результата
при отказе нет. Фильтр поиска — до 256 символов/1024 UTF-8 байтов без
управляющих знаков, `--limit` — целое 1..200.

## Формат и полнота

`source_format="unknown"` не превращается автоматически в Designer XML.
Поддержка определяется по совокупности **пути и прочитанного XML root**.
Designer-слой использует `Configuration.xml` или известный metadata folder с
`Name.xml` / `Name/Name.xml`, корнем `MetaDataObject`, единственным типом,
совпадающим с путём, и дочерним `Properties`. Явно объявленный EDT-слой
использует `Configuration/Configuration.mdo` и корневые
`<folder>/<Name>/<Name>.mdo` с прямым типом `mdclass:*`, UUID и `<name>`;
формы `Forms/.../*.form` читаются как bounded XML fields. Namespace
обрабатывается по local names. Это распознавание структуры для ограниченного
reader, не XML Schema validation и не доказательство происхождения выгрузки.
`format_decision.evidence` содержит не более трёх проверенных SourceRefs:
первый Configuration, первый валидный объект и первое несовпадение root/type,
если они встретились. Поле `evidence_scope="bounded_witnesses"` обозначает
примеры, а не полный перечень доказательств.

`.mdo` разбирается только при явном `source_format="edt"`. В смешанном или
`unknown` слое `.mdo` остаётся opaque и не повышает completeness, даже если рядом
есть похожий Designer XML. Несовпадение ожидаемого типа/root даёт явное
`unsupported`; malformed XML, DTD и resource-limit failures завершают вызов
ошибкой. Явный EDT-слой с Designer-кандидатом одновременно с `.mdo` также
остаётся `unsupported`, чтобы профили не смешивались молча.

Summary возвращает для каждого слоя:

- `status`: `supported` / `unsupported`;
- `completeness`: `supported_layer_inventory` / `unsupported_format`;
- `format_decision`: declared/detected/status/reason/evidence;
- `inventory_counts`: files, objects, modules, forms, commands, rights_documents;
- `count_basis`: подсчёт путей verified manifest; object roots проверены только
  для поддерживаемого слоя;
- `by_type` и configuration preview для поддерживаемого слоя;
- `parsed_rights=None`: права не разобраны в summary, это не ноль разрешений.

`objects=None` у неподдерживаемого слоя. В остальных inventory counters измеряется
число путей, а не их семантика. Файлы вне поддерживаемого path vocabulary остаются
в числе files, но не объявляются разобранными объектами. Вложенные формы и права
не разобраны в summary. Число modules относится к captured `.bsl/.os/.bsp` путям,
а не к числу процедур или успешных runtime-модулей.

Search добавляет `objects`, `total_matches`, `returned`. Поиск подстроки без
учёта регистра проверяет имя, синоним, тип и путь объекта. Если сам объект
не совпал, ищутся имя и отображаемый синоним реквизита, измерения, ресурса
или реквизита табличной части. В `matched_field` возвращается первое совпадение
владельца. Итоговый счётчик учитывает владельцев, каждый отдельно по своему слою.
Фильтр `metadata_type` применяется к владельцу и
сравнивается с английским типом без учёта регистра. `limit` — 1..200, строки —
не длиннее 256 символов. Total относится только к полностью просмотренным
поддерживаемым слоям. Неподдерживаемые слои сохраняются в `layers`; общий
`completeness="unsupported_layers"` не позволяет выдать частичное покрытие за полное.
`truncated` отдельно показывает ограничение списка matches.

## Вложенные сведения объекта

Object добавляет `object` с source_ref/type/name/synonym/observed_uuid и:

- `properties`: leaf projection XML Properties с сохранёнными строками,
  путями вложенности и XML attributes;
- attributes/tabular_sections/dimensions/resources, включая вложенные Properties;
- строковые references с `resolution="unresolved"`;
- forms и commands из той же директории объекта и того же слоя;
- form_documents (`Forms/.../Ext/Form.xml`, EDT `Forms/.../*.form` и собственный
  `CommonForms/Name/Ext/Form.xml`) с полями и ограниченной коллекцией `events`.
  Учитываются элементы Event с простым именем обработчика в тексте. В Companion
  для Designer Form.xml переход строится по проверенному модулю того же слоя
  и пути Form/Module.bsl. Если деклараций несколько или нет, переход отклоняется.
  В профиле разработки Rust отдельно читает исходник формы объекта EDT через
  `source-read` при раскрытии узла. Из пары `handlers/event` и `handlers/name`
  переход использует имя и соседний Module.bsl того же слоя. Поле `events`
  в ответе Core по-прежнему отражает только элементы Event.
  Разрешение динамических событий и проверка исполнения на платформе остаются открытыми.
- modules с проверенным SourceRef, raw size, encoding metadata и
  `status="verified_bytes"`; BSL здесь не декодируется и не переписывается;
- rights из `Ext/Rights.xml`, если он присутствует в этом снимке.

Коллекции имеют `items`, `total`, `truncated`. В XML-коллекциях total считается
по полностью разобранному bounded дереву. У assets total — inventory count;
прочитаны только возвращаемые первые items, остальные не получают SourceRefs в
результате. Общий `truncated` учитывает вложенные коллекции. XML projection не
заменяет весь исходный документ: будущий enricher читает полный raw XML по
SourceRef через **тот же** `ctx.sources`, повторяя авторизацию и hash verification.

Rights сообщает количество XML объектов, объявленных rights и явно enabled
true/false. Неизвестное/отсутствующее boolean значение или имя даёт
`status="uninterpreted_values"`, `enabled_rights=None`. Отсутствие файла даёт
`status="absent_in_snapshot"`, `counts=None`; malformed/неподдерживаемый root
не превращается в нулевые counts. Даже `status="parsed"` означает только
прочитанные XML declarations: effective platform permissions, RLS, опасность
действий и безопасность конфигурации не доказаны.

## Пределы и ошибки

`MetadataLimits` позволяет только уменьшать следующие hard maxima:

| Опция | По умолчанию / максимум |
|---|---|
| `max_xml_bytes` | 4 MiB на XML |
| `max_nodes` | 50 000 XML nodes на документ |
| `max_depth` | 64 |
| `max_inventory` | 20 000 source entries |
| `max_collection` | 200 items |
| `max_total_bytes` | 64 MiB raw source bytes за use case |
| `max_asset_bytes` | 16 MiB на непрозрачный asset/module |

Manifest size проверяется до открытия source bytes. XMLParser получает исходные
bytes и учитывает encoding declaration; UTF-8, UTF-16 LE/BE и CP1251 проверены
тестами. DTD отвергается callback `TreeBuilder.doctype` после распознавания
encoding, до обработки declarations. Пользовательские и внешние entities не
разрешены; стандартные XML escapes (`&amp;` и т.п.) остаются обычным XML.
Bytes/node/depth превышение и malformed XML имеют явные ошибки. Нет
`errors="ignore"`, fetch внешних документов или parse-error-to-empty recovery.

Коды: `CONTEXT_REQUIRED`, `SNAPSHOT_REQUIRED`, `PROJECT_FORBIDDEN`,
`SOURCE_LAYER_NOT_FOUND`, `SOURCE_PATH_UNSAFE`, `METADATA_OBJECT_NOT_FOUND`,
`METADATA_FORMAT_UNSUPPORTED`, `XML_FORBIDDEN`, `XML_INVALID`,
`METADATA_LIMIT_EXCEEDED`, `INVALID_QUERY_OPTIONS`. Ошибки повреждённого снимка
сохраняют исходные core-коды. При превышении inventory/byte limit totals не
выдаются. Ошибки конкретного XML включают его SourceRef, ошибки авторизации — нет.

Лимит raw source bytes относится к содержимому, запрошенному metadata reader.
Он отделён от полного raw hash verification generation и работы resolver. Одна
операция использует [сессию чтения](SNAPSHOT-READ-SESSIONS.md): manifest разбирается
один раз, полный inventory проверяется на входе и выходе, expected files остаются
под удерживаемыми handles. Точные search totals требуют полного metadata scan,
но не удержания всех XML-деревьев в памяти. Large-config приёмка и RAM требуют
отдельного фактического измерения; эта документация не объявляет p95 результат.

## Проверка и границы доказательств

`tests/integration/test_project_core_metadata.py` публикует реальный S1 через Go
scanner и Windows capture, останавливает enrichment перед nested form read,
изменяет XML, удаляет живые module/rights files и публикует S2. Все возвращённые
XML/form/module/rights refs и bytes остаются S1. Дополнительно меняется объявленный
формат текущей source configuration: старый reader сохраняет descriptors S1.
Три слоя с одинаковыми именами/UUID/путями остаются отдельными. Другой principal
и отозванный membership не достигают retained IO.

Unit-тесты проверяют DTD в UTF-8/UTF-16 LE/BE, invalid encoding/XML, byte/node/depth
bounds, отсутствие скрытых нулей, смешанное format coverage, полный session inventory,
точные object selectors, ограничение коллекций и отзыв доступа во время чтения.
Эти тесты не служат подтверждением исполнения на платформе, structural apply, полного EDT-покрытия,
форм-дизайнера, HTTP cutover или завершения E1–E4. EDT `.mdo` покрывает только
проверенные корневые объекты и bounded form documents.

Первичные API references: [ElementTree custom TreeBuilder](https://docs.python.org/3.11/library/xml.etree.elementtree.html#xml.etree.ElementTree.TreeBuilder),
[Python XML vulnerabilities](https://docs.python.org/3.11/library/xml.html#xml-vulnerabilities).


## Evidence v2 и привязка полного прохода

`parser="designer_xml_v1"` не меняется: грамматика, полнота и ограничения
интерпретации сохранены. `evidence_schema="metadata_scan_v2"` меняет observable
смысл `source_refs`: клиент больше не вправе считать длину этого списка числом
просмотренных XML. В нём остаются точные refs выбранного результата, configuration
и bounded witnesses. Остальные просмотренные документы представлены counts и
хешем набора входов. Лимит HTTP 2 MiB сохраняется; большие scalar values или
много слоёв могут по-прежнему привести к явному отказу по лимиту.

`validation_summary.generation` содержит flat `project_id`, `snapshot_id`,
`manifest_hash`, `source_digest`, `graph_hash`, `verified_source_files`,
`verified_derived_files`, `verified_source_bytes`, `verified_total_bytes`,
`all_expected_files_verified=true`, `inventory_checks="entry_exit"`,
`expected_bytes_protected="retained_handles"`,
`temporal_namespace_atomicity="not_proven"`. Эта часть появляется только после
успешного завершения сессии, финальной авторизации и закрытия handles. Полная
проверка включает opaque источники, derived files и graph, даже если metadata
их не интерпретирует. Manifest hash идентифицирует весь ожидаемый набор.

`validation_summary.metadata_scan` содержит `selected_layers` в порядке ordinal,
`selection_policy="designer_candidates_or_declared_edt_mdo_v1"`,
`all_selected_candidates_examined`, а также два независимых счётчика:

- `xml_candidates`: `candidate_count`, `parsed_count`, `matching_root_count`,
  `refs_sha256`. Root/type mismatch не превращается в supported слой; полные
  counts относятся к фактическому проходу, даже если его итог unsupported.
- `opaque_mdo`: `verified_count`, `refs_sha256`; для явного EDT слоя status
  `parsed`, для неподдержанного смешанного слоя — `verified_bytes`.

Per-layer `format_decision.scan` содержит те же counts/digests для одного слоя
и status. Явный EDT слой с корректными `.mdo` получает XML status `examined`,
`parsed_count` по фактически разобранным корням и `opaque_mdo.status="parsed"`.
Смешанный или unknown слой с `.mdo` сохраняет `skipped_unsupported_format` и
`opaque_mdo.status="verified_bytes"`; он не становится supported. EDT без
кандидатов остаётся unsupported с нулевым opaque count. При отсутствии
Designer candidates в обычном слое status `no_candidates`, поддержка тоже не
объявляется.

Digest определяется точно: SHA256 от canonical JSON (`canonical_bytes`) объекта
с `domain="rentgen.metadata.examined_refs.v1"`, полным `snapshot`,
`parser="designer_xml_v1"`, `selected_layers`, `kind` (`xml_candidates` либо
`opaque_mdo`) и `records`. Каждый record имеет `layer_id`, `relative_path`,
`raw_sha256`; порядок — ordinal слоя, затем UTF-8 bytes полного пути. В records
входят только фактически разобранные XML либо проверенные opaque `.mdo`, отдельно.
Per-layer digest использует selected_layers из единственного layer_id.

Digest связывает наблюдение reader с воспроизводимым набором входов; это не
подпись и не самостоятельное криптографическое доказательство разбора или counts.
Для независимой проверки можно перечислить source pages того же снимка,
применить опубликованное правило candidates, прочитать exact refs и воспроизвести
разбор/хеш. Нового persisted index, proof receipt или скрытого cache нет.

Summary и search разбирают XML по одному, сохраняют только counts и bounded
previews. Search limit 1 не останавливает поиск до последнего кандидата: поздний
matching объект влияет на exact total, поздний root mismatch отменяет provisional
результаты всего слоя. Object сохраняет дерево только exact выбранного объекта;
его формы, права и модули читаются до выхода из той же сессии. Проверки deadline
выполняются до/после parse и materialization. Результат не выдаётся до exit inventory;
временно созданный и удалённый между проверками неиспользованный файл не объявляется
обнаруженным.
