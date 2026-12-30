# Рентген · Перенос истории учебного склада

Перенесём десять команд склада `SKLAD-01` в новый журнал. Затем добавим
одиннадцатую и проверим её после восстановления. На отдельной копии
проведём новую накладную и вернёмся к шагу 11. Используйте только
учебные файлы. Подключения к базе и обратной загрузки в исходную систему здесь нет.

В [опыте `5a35f79`](../../docs/product/evidence/expense-5a35f79.json)
на Linux проверили перенос и восстановление двух полных копий.
В [проверке `3fefeef`](../../docs/product/evidence/expense-3fefeef.json) повторили
этот маршрут и [сверили дополнение и печатную форму](../../scripts/verification/expense_transfer.py).
В [проверке `9fff05a`](../../docs/product/evidence/expense-9fff05a.json)
после восстановления [провели RN-003 и отдельно вернулись к шагу 11](#продолжить-работу-и-вернуться-к-шагу-11).
Новая команда [сравнения копий](#оценить-потери-перед-возвратом) ещё ждёт CI.

## Сверить расчёт до переноса

Выполняйте блоки по порядку в одном отдельном сеансе Bash из каталога
`rust/posting-core` на тестовой машине Linux. Нужны [собранный CLI](README.md#проверить-в-командной-строке),
`jq`, `cmp` и `sha256sum`. Работайте от обычного пользователя. При ошибке
остановитесь и сохраните файлы опыта.

```sh
set -euo pipefail
set -C
umask 077
bin=target/release/rentgen-expense
scenario=fixtures/expense.json
expected=fixtures/expected.json
"$bin" compare "$scenario" "$expected"
```

[Сценарий](fixtures/expense.json) задаёт остатки и команды. [Ручной эталон](fixtures/expected.json)
задан независимо. Не заменяйте его выводом `run`. Должно получиться
`{"matched":true,"path":null}`. При расхождении `compare` завершится
с кодом 1 и покажет в `path` первое различие. Например,
`$.trace.steps[5].status` указывает на результат шестой команды.
Для неё ожидается `INSUFFICIENT_STOCK`. Неверный формат даёт код 2
и `INVALID_SCENARIO` или `INVALID_REPORT` в stderr.

## Сохранить и проверить план

```sh
work=$(mktemp -d target/transfer.XXXXXXXX)
printf '%s\n' "$work"
live="$work/live"
plan="$work/plan.json"
"$bin" transfer-plan "$scenario" "$expected" SYNTH > "$plan"
"$bin" transfer-plan "$scenario" "$expected" SYNTH | cmp - "$plan"
jq '{warehouse,steps,rejected,products,documents,movements,reversals}' "$plan"
```

`cmp` при совпадении ничего не выводит. В плане `rentgen.expense.transfer/1`
для `SKLAD-01` ожидаются 4 товара, 2 накладные, 10 шагов, 5 отказов и 12
движений. Пары `[[8,1],[10,7]]` связывают отмены с исходными проведениями.
В `attestation` находится [квитанция расчёта](README.md#квитанция-расчёта).
При расхождении с эталоном CLI вернёт `TRANSFER_MISMATCH` без плана.

```sh
pin=$(sha256sum < "$plan" | cut -d ' ' -f 1)
printf '%s\n' "$pin"
```

Сохраните путь `work` и проверенный SHA-256 отдельно. Нужны 64 строчных
шестнадцатеричных знака для **всего вывода `transfer-plan` с завершающим LF**.
Поле `history_sha256` относится только к компактному JSON истории без LF.
Каждый вызов переноса строит план заново. В него входят хеши исходных
байтов обоих файлов, поэтому даже изменение пробелов может привести
к `TRANSFER_PIN_MISMATCH`. Не подставляйте новый хеш в начатый перенос.

Обе команды переноса читают сценарий до 256 КиБ и отчёт до 1 МиБ из файлов.
Значение `-` не принимается. Обязательный идентификатор опыта `SYNTH`
состоит из 1–20 символов `A–Z`, `0–9`, `_` и `-`. Шаги, включая отказы,
получат ID владельца от `MIG-SYNTH-01` до `MIG-SYNTH-10`.

## Подготовить по частям и открыть журнал

Каталог `$work` принадлежит владельцу и закрыт для остальных пользователей
(`0700`). Оставьте имя `live` свободным. Параметр `through` включает указанный
шаг. Допустимы числа от 0 до числа команд без знака и ведущих нулей, иначе
получите `INVALID_STEP`. Предел истории — 64 команды. Ноль означает начальные
остатки. Если команд нет, при нуле публикуется весь журнал.

```sh
"$bin" journal transfer "$live" "$scenario" "$expected" SYNTH "$pin" 7
test ! -e "$live"
"$bin" journal transfer "$live" "$scenario" "$expected" SYNTH "$pin" 8
"$bin" journal transfer "$live" "$scenario" "$expected" SYNTH "$pin" 8
test ! -e "$live"
"$bin" journal transfer "$live" "$scenario" "$expected" SYNTH "$pin" 10
"$bin" journal transfer "$live" "$scenario" "$expected" SYNTH "$pin" 10
```

| `through` | `resumed_from` | `published` | `already_published` | Что произошло |
|---|---|---|---|---|
| 7 | 0 | `false` | `false` | Подготовлены семь команд |
| 8 | 7 | `false` | `false` | Учтена отмена шага 1 |
| 8 | 8 | `false` | `false` | Повтор без добавления команд |
| 10 | 8 | `true` | `false` | Готовый журнал появился под именем `live` |
| 10 | 10 | `true` | `true` | Повтор после возможной потери ответа |

До последнего шага рабочего журнала нет. **Сохраните служебный каталог
с префиксом `.expense-transfer-` и после публикации.** В нём `checkpoint.json`
связывает подготовленную историю с планом, родительским каталогом и именем
назначения. На последнем шаге рядом появляется `publication.json`. Он хранит
имя временного каталога `.expense-init-<pid>-<номер>` и хеши SHA-256 плана,
контрольной точки и файла `transfer.json` целиком.

Затем программа переименовывает временный каталог в `live`. Журнал
появляется целиком с файлами `history.json` и `transfer.json`. Для переноса
и повтора нужны права ровно `0700` на каталоги и `0600` на служебные файлы.
Доступ другим UID не выдан. Команда `journal permissions` вернёт `NO_ACCESS_POLICY`.

Проверьте отчёт и [запрос за шаги 7–8](fixtures/query.json).

```sh
"$bin" journal report "$live" | jq -e --slurpfile ref "$expected" '. == $ref[0]'
"$bin" journal query "$live" fixtures/query.json
"$bin" print-form "$scenario" 9 > "$work/print-9.json"
"$bin" journal print-form "$live" 9 | cmp - "$work/print-9.json"
```

Ожидаются `true` и строка `["CABLE",107500,7500,12500,112500]`.
Из 107,5 м кабеля выдали 7,5 м, вернули 12,5 м. Осталось 112,5 м.
Сравнение [печатной формы](README.md#печатная-форма) должно пройти без вывода.
Шаг 9 — действующее проведение `RN-001`, ревизия 3.

## Проверить возврат с учётом новой операции

Для `init`, `restore`, `restore-delta`, `transfer`, `backup` и `backup-delta` выберите
свободное имя нового каталога или файла. В текущем коде зарезервированы
`-`, `history.json`, `access.json`, `transfer.json`, `checkpoint.json` и
`publication.json`. Само имя и любой компонент фактического пути родительского
каталога не должны начинаться с `.expense-transfer-`, `.expense-init-`,
`.expense-backup-` или `.pending-`. Не пишите рядом с `checkpoint.json` или
`publication.json`. В каталоге с `history.json` можно сохранить файл копии
с обычным именем. Для нового журнала выберите другой каталог.

Сначала сохраните десять шагов. Затем отмените проведение `RN-001`
с шага 9 и сделайте вторую копию. Не вводите другие документы во время
сверки. В копии на шаге 10 новой отмены ещё нет.

```sh
"$bin" journal backup "$live" "$work/10.backup" > "$work/10.json"
cat > "$work/extra.json" <<'JSON'
{"warehouse":"SKLAD-01","request_id":"AFTER-TRANSFER",
 "command":{"op":"cancel","document":"RN-001","expected_revision":3,"lines":[]}}
JSON
"$bin" journal apply "$live" "$work/extra.json" > "$work/receipt.json"
jq '{position,step}' "$work/receipt.json"
"$bin" journal register "$live" 10 11
"$bin" journal backup "$live" "$work/11.backup" > "$work/11.json"
```

Проверьте позицию 11, статус `OK` и ревизию 4. Оба движения ссылаются
на шаг 9. Возвращены 2,5 м кабеля и 6 розеток. Остатки снова начальные,
но теперь в истории 11 записей. Попытка повторить первоначальный перенос
на `live` даст `TRANSFER_CONFLICT`. Восстановление поверх `live` отклоняется
с `ALREADY_EXISTS`.

Восстановите каждую копию в **отдельный новый каталог**. Для `restore`
берите SHA-256 из квитанции соответствующей копии. Сохраните квитанции
отдельно от копий для дальнейшей сверки.

```sh
for n in 10 11; do
  trusted=$(jq -er --argjson n "$n" 'select(.entries == $n) | .sha256' "$work/$n.json")
  "$bin" journal restore "$work/copy-$n" "$work/$n.backup" "$trusted" > "$work/report-$n.json"
done
"$bin" compare "$scenario" "$work/report-10.json"
"$bin" journal print-form "$work/copy-10" 9 | cmp - "$work/print-9.json"
"$bin" journal report "$live" | cmp - "$work/report-11.json"
"$bin" journal apply "$work/copy-11" "$work/extra.json" | cmp - "$work/receipt.json"
"$bin" journal report "$work/copy-11" | cmp - "$work/report-11.json"
```

Первая копия должна совпасть с первоначальным расчётом, вторая — с текущим
журналом. Повтор `AFTER-TRANSFER` в ней возвращает квитанцию позиции 11.
Двенадцатого шага нет. Если появились новые документы, остановите запись,
сделайте свежую копию и сверьте все новые шаги на ней. Старую копию
оставьте для сравнения.

В `3fefeef` копия из 10 записей вернула прежнюю форму шага 9. После
отмены на шаге 11 запрос этой формы дал `POSTING_REVERSED` в самом
журнале и после обоих способов восстановления 11 записей.

`journal export` выдаёт только сценарий для расчёта. В нём отсутствуют
ID запросов и права. [Резервная копия](README.md#резервная-копия-и-проверка-восстановления)
сохраняет ID, включая отказы. Права и отметка переноса в копию не входят.
Восстановленный журнал нельзя использовать для продолжения переноса.

## Восстановить журнал из полной копии и дополнения

Продолжайте в том же сеансе без новых записей. Команды выполняет
владелец в Linux. Через `journal call` они недоступны даже с ролью `post`.

```text
rentgen-expense journal backup-delta DIR BASE_FILE BASE_SHA256 DELTA_FILE
rentgen-expense journal restore-delta NEW_DIR BASE_FILE BASE_SHA256 DELTA_FILE DELTA_SHA256
```

Основой служит `10.backup`. В дополнение войдёт только отмена на шаге 11.
Полная копия `11.backup` нужна здесь для независимой сверки. Берите SHA-256
из сохранённых квитанций. Поле `sha256` в каждой квитанции относится ко
всему файлу с завершающим LF. Храните квитанции отдельно от файлов.

```sh
base_sha=$(jq -er 'select(.entries == 10) | .sha256' "$work/10.json")
final_sha=$(jq -er 'select(.entries == 11) | .sha256' "$work/11.json")
delta="$work/10-to-11.delta"
"$bin" journal backup-delta "$live" "$work/10.backup" "$base_sha" "$delta" \
  > "$work/delta-receipt.json"
delta_sha=$(jq -er --arg base "$base_sha" --arg final "$final_sha" '
  select(.warehouse == "SKLAD-01" and .base_entries == 10 and
         .added_entries == 1 and .entries == 11 and
         .base_sha256 == $base and .final_sha256 == $final) | .sha256
' "$work/delta-receipt.json")
```

Для `NEW_DIR` выберите **свободное имя каталога**. В `DELTA_SHA256` передайте
поле `sha256` из квитанции дополнения. До создания журнала `restore-delta`
проверяет оба файла, повторяет историю и сравнивает SHA-256 получившейся
полной копии с `final_sha256`.

```sh
recovered="$work/copy-delta"
"$bin" journal restore-delta "$recovered" "$work/10.backup" "$base_sha" \
  "$delta" "$delta_sha" > "$work/report-delta.json"
cmp "$work/report-11.json" "$work/report-delta.json"
"$bin" journal apply "$recovered" "$work/extra.json" | cmp - "$work/receipt.json"
"$bin" journal backup "$recovered" "$work/from-delta.backup" > "$work/from-delta.json"
cmp "$work/11.backup" "$work/from-delta.backup"
```

Все три сравнения должны пройти без вывода. Ожидаются 11 записей с ID,
в том числе 5 отказов. Повтор отмены должен вернуть прежнюю квитанцию.
До конца опыта оставьте доступ только владельцу. Совпадение хешей
подтверждает состояние на шаге 11.
Если с тех пор были записи, остановите ввод и получите новое дополнение
к той же полной копии и свежую полную копию для проверки.

В `3fefeef` дополнение с одной отменой заняло 429 байт. После восстановления
совпали ответы на все 11 запросов, включая пять отказов. Полная копия
восстановленного журнала побайтно совпала с `11.backup`. Программа отклонила
пустое дополнение, неподходящую основу, неверный хеш, повреждённый файл
и попытку перезаписать существующий каталог.

* `DELTA_EMPTY` означает, что после полной копии записей нет.
  При `BASE_MISMATCH` проверьте выбор основы. Начальные остатки и все
  прежние команды с ID, включая отказы, должны совпасть с началом журнала.
* У [исправления](README.md#исправление-в-журнале-linux) через канал
  отмена и повторное проведение одного документа должны попасть в один файл.
  Разрыв пары `U22102:FIX-C` и `U22102:FIX-P` даст `CORRUPT_DELTA`.
  У владельца одни суффиксы `-C` и `-P` не доказывают связь команд.
* При `INVALID_SHA256` проверьте формат хеша — 64 строчных шестнадцатеричных
  знака. `BACKUP_MISMATCH` и `DELTA_MISMATCH` означают расхождение с доверенным
  SHA-256 соответствующего файла. При `CORRUPT_BACKUP` или `CORRUPT_DELTA`
  проверьте исходные файлы и квитанции. Не меняйте хеши вручную.
* При `UNSAFE_BACKUP` проверьте путь и права. Полная копия и дополнение
  создаются с правами `0600`. При чтении нужны обычные файлы до 512 КиБ
  каждый, без символьных и дополнительных жёстких ссылок. UID владельца
  должен совпадать с эффективным UID процесса. У группы и остальных
  пользователей не должно быть прав.
  Занятое имя файла или каталога даёт `ALREADY_EXISTS`.

## Продолжить работу и вернуться к шагу 11

В `9fff05a` [этот опыт](../../scripts/verification/expense_transfer.py) прошёл
на Linux. После перезапуска повтор вернул ту же квитанцию без второго
списания. Исходный журнал остался на шаге 11.

Продолжайте в том же сеансе. Оставьте исходный `$live` на шаге 11.
Выдачу по `RN-003` проведите только в `$recovered`, который получили
из полной копии и дополнения. Сохраните исходные строки вместе с ID.

```sh
request="$work/request-12.json"
cat > "$request" <<'JSON'
{"warehouse":"SKLAD-01","request_id":"AFTER-RESTORE",
 "command":{"op":"post","document":"RN-003","expected_revision":0,
 "lines":[{"sku":"SOCKET","milli":3000},{"sku":"CABLE","milli":1250},{"sku":"CABLE","milli":2500}]}}
JSON
"$bin" journal apply "$recovered" "$request" > "$work/receipt-12.json"
jq -e '.position == 12 and .step.status == "OK" and .step.revision == 1' "$work/receipt-12.json"
"$bin" journal apply "$recovered" "$request" | cmp - "$work/receipt-12.json"
"$bin" journal register "$recovered" 11 12
jq '.after = 11 | .through = 12' fixtures/query.json > "$work/query-12.json"
"$bin" journal query "$recovered" "$work/query-12.json"
"$bin" journal print-form "$recovered" 12 > "$work/print-12.json"
jq '{document,revision,lines,totals}' "$work/print-12.json"
```

Повтор должен вернуть ту же квитанцию без второго списания. В форме
остаются три строки, в регистре два движения. Выдали 3 розетки и 3,75 м
кабеля. Ожидается строка `["CABLE",120000,3750,0,116250]`. Остатки в
тысячных — `CABLE` 116250, `SOCKET` 37000, `SWITCH` 24000, `DUCT` 75000.
Если в повторе с тем же ID заменить строки их итогами, получится
`REQUEST_CONFLICT`. Несмотря на равенство сумм, тело команды изменилось.

### Оценить потери перед возвратом

[Сравнение двух полных копий](README.md#сравнение-двух-полных-копий)
реализовано и ещё ждёт проверки в CI. Команда `compare-backups` только
читает файлы и показывает, что останется за пределами старой копии.
Она не восстанавливает журнал и не проверяет, были ли записи после
создания файлов.

**Остановите ввод и сохраните копию с шагом 12.** Первой укажите
`11.backup` и её `$final_sha` из квитанции `11.json`. Второй — `12.backup`
и её собственный `$sha12` из `12.json`. Храните квитанции отдельно.
Не подставляйте вместо них хеши, заново вычисленные по проверяемым файлам.

```sh
"$bin" journal backup "$recovered" "$work/12.backup" > "$work/12.json"
sha12=$(jq -er 'select(.entries == 12) | .sha256' "$work/12.json")
test "$(sha256sum < "$work/12.backup" | cut -d ' ' -f 1)" = "$sha12"
preview=$("$bin" journal compare-backups "$work/11.backup" "$final_sha" \
  "$work/12.backup" "$sha12")
interval=$("$bin" journal register "$recovered" 11 12)
jq -e --arg old "$final_sha" --arg new "$sha12" --argjson interval "$interval" '
  select(.schema == "rentgen.expense.backup-comparison/1" and .warehouse == "SKLAD-01" and
         .base_sha256 == $old and .current_sha256 == $new and
         .base_entries == 11 and .current_entries == 12 and
         .status == "extended" and .register == $interval) | .missing
' <<< "$preview"
```

В `missing` ожидается одна запись.

```json
[{"step":12,"document":"RN-003","op":"post","revision":1,"status":"OK","posted":true}]
```

В копии на шаге 11 нет выдачи трёх розеток и 3,75 м кабеля. В `register`
должны быть те же два движения, что в журнале за шаг 12. UID и ID запросов
в сравнении отсутствуют. Для повторного ввода сохраните `$request`.
При `BACKUP_DIVERGED` истории расходятся. Не переносите операции между
ними автоматически. Обратный порядок этих двух копий даст `BACKUP_REVERSED`,
а чужой хеш у любого файла — `BACKUP_MISMATCH`.

**Если нужна только оценка, остановитесь здесь.**

### Восстановить шаг 11 отдельно

Следующие команды относятся только к учебному примеру. Оставьте свободным
имя `rollback-11`. Команда `restore` сама создаст каталог. Уже существующий,
даже пустой, даст `ALREADY_EXISTS`. Сохраните оба журнала `$live`
и `$recovered`. Переключения пользователей и отката рабочей базы здесь нет.

```sh
rollback="$work/rollback-11"
"$bin" journal restore "$rollback" "$work/11.backup" "$final_sha" | cmp - "$work/report-11.json"
"$bin" journal apply "$rollback" "$work/extra.json" | cmp - "$work/receipt.json"
```

Сейчас в `$rollback` одиннадцать шагов. Форма шага 9 по-прежнему даёт
`POSTING_REVERSED`, форма шага 12 — `INVALID_STEP`, запрос с границей 12 —
`INVALID_RANGE`. Чтобы остаться на шаге 11, остановитесь здесь.

Для учебной сверки проведите сохранённый запрос ещё раз **только в отдельной
копии**. В ней пока нет ID `AFTER-RESTORE`, поэтому это новая запись.

```sh
"$bin" journal apply "$rollback" "$request" | cmp - "$work/receipt-12.json"
"$bin" journal print-form "$rollback" 12 | cmp - "$work/print-12.json"
"$bin" journal backup "$rollback" "$work/replayed-12.backup" > "$work/replayed-12.json"
cmp "$work/12.backup" "$work/replayed-12.backup"
replayed_sha=$(jq -er 'select(.entries == 12) | .sha256' "$work/replayed-12.json")
"$bin" journal compare-backups "$work/12.backup" "$sha12" \
  "$work/replayed-12.backup" "$replayed_sha" |
  jq -e '.status == "identical" and .missing == [] and .register == null'
"$bin" journal report "$live" | cmp - "$work/report-11.json"
```

В `9fff05a` после повтора в отдельном каталоге квитанции, формы и полные
копии с шагом 12 совпали побайтно. Журнал с новой выдачей остался цел.

Восстановление не переносит последующие документы автоматически и не
отменяет уже выполненную выдачу. Не ведите запись параллельно в двух
копиях. Перед продолжением сверьте все новые операции и выберите один
журнал. В нём [выдайте права заново](README.md#два-пользователя-одного-склада)
после проверки UID. Права на [печать накладной](README.md#печать-одной-накладной-через-канал)
и [отмену одной ревизии](README.md#отмена-одной-ревизии-через-канал)
в резервную копию не входят.

## Если ответ не пришёл

* При `COMMIT_UNKNOWN`, ошибке вывода `WRITE_FAILED` или потере связи
  запись могла завершиться. Приостановите новые операции. Для переноса
  повторите ту же команду с прежними файлами, каталогом, ID, хешем и
  границей. При `JOURNAL_BUSY` повторите позже. Для `apply` повторите тот
  же `request_id` и тело команды, сохранив ответ в новый файл. Для `restore`
  и `restore-delta` сначала проверьте `journal report` в новом каталоге.
  Если потеряна квитанция `backup` или `backup-delta`, сохраните файл
  и создайте ещё один под новым именем.
* Если сбой произошёл после записи `publication.json`, но до переименования,
  повтор завершит перенос только с исходным временным каталогом (те же
  устройство и inode). В примере получите `resumed_from=10` и `already_published=false`.
  После переименования повтор сверяет журнал без перезаписи (`already_published=true`).
  Если готовый `live` перенесли, новая копия под прежним именем не появится.
* Если история изменилась или появился `access.json` даже с пустым списком,
  повтор переноса даст `TRANSFER_CONFLICT`. Обычные операции
  и [выдача прав](README.md#два-пользователя-одного-склада) остаются доступны.
  Повтор требует сохранённых служебных файлов, того же плана и шага
  не ниже уже подготовленного. При конфликте
  остановитесь, сохраните каталоги, проверьте историю и права. Не меняйте
  служебные файлы вручную.
* Опыт требует [локальной файловой системы Linux](README.md#журнал-одного-склада)
  и доверенного пути. Если сам владелец подменит или вернёт к прежней версии
  все служебные данные, проверка может этого не обнаружить.
