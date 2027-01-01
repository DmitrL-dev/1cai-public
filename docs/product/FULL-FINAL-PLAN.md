# Полный финальный релиз: текущий план и реестр требований

Дата исходной сверки: **15 октября 2026**. Цель — реализовать все текущие планы и достичь полного финального релиза. Выпущенные Core dev19 / Companion 0.1.20 остаются исходной компонентной prerelease-поставкой; её публикация эту цель не закрыла.

База реестра — `main` **`f287412502e1af514bf00e8f894779048c18c675`**. Ниже сохранены **127 устойчивых ID** и точные источники на этой базе, включая все **24 сквозных IDE-сценария**. ID не меняются при переносе требования в другой блок. Краткая строка не отменяет полных критериев исходного документа.

[Порядок разработки](../../ROADMAP.md#порядок-разработки) ·
[Целевая архитектура](../../ARCHITECTURE.md#целевая-архитектура-ide) ·
[Распределение требований](#требования-по-этапам) · [Зависимости](BACKLOG.md)
· [Проверки исходников](CONTINUATION.md)
· [Исходная платформа и Zword](#дополнительные-условия-по-платформе)

## Независимое исполнение

**30 декабря 2026.** В полный план включена [полная замена исходной платформы](INDEPENDENT-RUNTIME.md).
Цель охватывает исполнение прикладных решений, данные, клиент, обновление
и восстановление без установленной исходной среды. На переходном этапе
новый исполнитель можно будет проверять из знакомой формы. Сохраняем
127 исходных ID и 24 сценария. На каждом из восьми этапов добавляем
[отдельную проверку самостоятельности](INDEPENDENT-RUNTIME.md#восемь-этапов-замены).
Готовность IDE сама по себе не подтверждает готовность платформы.

Первая [сверка на `a3a0226`](evidence/expense-a3a0226.json) охватывает
один учебный склад, десять команд и повторное открытие без сети.
На [`f8ea370`](https://github.com/DmitrL-dev/1cai-public/actions/runs/52719127367)
проверены исполнение двух функций BSL на Rust и восстановление журнала Linux.
На [`732e9f7`](evidence/expense-732e9f7.json) в двух CLI и четырёх
браузерных профилях проверены отказ и [исправление](../../rust/posting-core/README.md#исправление-в-журнале-linux).
Два пользователя Linux запросили последние 5 м. У одного списание,
у другого отказ. После восстановления новой выдаче прав предшествует
запрет доступа. Повторы возвращают те же ответы.

В [сборке `5a35f79`](evidence/expense-5a35f79.json) совпали результаты
[запроса](../../rust/posting-core/README.md#запрос-к-регистру) в CLI,
браузере, журнале и через локальный канал. В [переносе](../../rust/posting-core/TRANSFER.md)
проверены шаги 7 → 8 → 8 → 10, однократная публикация, повтор после обрыва
и восстановление полных копий до и после следующей отмены. Это один учебный
документ, два экземпляра и десять входных команд.

На [`3fefeef`](evidence/expense-3fefeef.json) действующую накладную
сверили в пяти браузерных профилях и двух CLI. Отмена закрыла печать.
Журнал из копии и дополнения совпал с полной копией на шаге 11.
В [отладчике](../../integrations/expense-debug/README.md) на Linux и Windows
активировался кадр на строке 67. Запрос исходника не поступил.

На [`2753688`](evidence/expense-2753688.json) прошли **14 из 14 заданий**.
В Linux проверены права на печать одной накладной, отмену одной ревизии
и изменение одной строки с повторяющимся товаром. На Apple Silicon
и Intel в Chromium повторили тот же сценарий без сети.
На двух пронумерованных листах A4 сверены 32 строки и 32 итога.
После восстановления одновременно запросили последние 5 м кабеля.
Товар получил один пользователь. В отдельном опыте сверили все 12 ответов после
перезапуска и состав изменений с шага 11 до шага 12.

На Linux и Windows прошла прямая проверка DAP. В обоих окнах VSCodium
на пути 67 → 71 → 93 → 92 проверены позиции, два кадра и завершение с кодом 0.

При переходе между двумя версиями программы восстановили обе копии
в разных каталогах. В форме сверили остатки и состав движений до возврата.
При двух одновременных исправлениях одной строки сохранилась одна правка.
Проверены повтор после потери ответа и четыре прерывания первой записи
журнала версии `/3`. После двух переносов между контейнерами Linux
с неизменными UID повторные ответы совпали, товар вернулся один раз.

На [`c6f32f1`](evidence/expense-c6f32f1.json) прошли два сеанса отладки
в каждом окне VSCodium и два переноса журнала на новые UID в Linux.
В обоих CLI и шести браузерных профилях совпала сохранённая копия
пробного расчёта. Все десять команд воспроизвели без сети.

На Linux [три сборки накладной](BREAKPOINTS.md#от-сохранения-до-стека)
различают снимок и два сохранения одинаковой правки. Проверены оба кадра
и 15 отказов. На [`ed3e296`](evidence/expense-ed3e296.json) дополнительно
сверили клавиши редактора в Linux и перенос журнала между тремя машинами.
На [`c3c2221`](evidence/expense-c3c2221.json) совпали копии с черновиками
в шести браузерных профилях и двух CLI. [Переходы между версиями](../../rust/posting-core/TRANSFER.md#возврат-к-предыдущей-сборке)
сохранили все пять записей в каждой из двух историй. На [`4736e6b`](evidence/expense-4736e6b.json)
[продолжение истории](../../rust/posting-core/README.md#обновить-историю-без-потери-черновиков)
оставило ввод и выбранный шаг на месте. На [`3b877d5`](evidence/workbench-3b877d5.json)
проверили [возврат к сохранённой версии](WORKBENCH.md#вернуть-рабочую-копию-к-сохранённому-тексту)
и [условную точку](BREAKPOINTS.md#как-отличить-два-прохода-одной-строки).
В [сборке `033bcdf`](evidence/expense-033bcdf.json) выбор событий в форме
и отладчике совпал. Для двух одинаковых сохранений [в окне Linux](evidence/saved-editor-033bcdf.json)
каждая программа приняла только свою ссылку на исходник.
На [`35cbba5`](evidence/expense-35cbba5.json) прошли [два запуска CLI на Mac](../../rust/posting-core/README.md#проверка-cli-на-mac).
На [Windows](evidence/saved-windows-4d57829.json) и [Linux](evidence/saved-editor-4d57829.json)
сверили два сохранения в установленном редакторе. В [двух одновременных сеансах](BREAKPOINTS.md#два-отладчика-одновременно)
второй отладчик сохранил свои данные после отключения первого. Оба
сохранения содержали один текст. В [следующем запуске](BREAKPOINTS.md#возврат-к-исходному-снимку)
после двух сохранений нужно открыть исходный снимок, сверить новый
текст и отказы по прежним ссылкам. Установка всего комплекта на целевой
машине открыта.

В [опыте со знаком равенства](../../rust/posting-core/README.md#что-изменит-один-знак-в-bsl)
на [`4d57829`](evidence/expense-partial-4d57829.json) сверили десять шагов
в CLI и браузере. Правка одной строки перенесла выдачу с шага 6 на шаг 7.
На [`b81eac9`](evidence/expense-partial-b81eac9.json) сверили выдачу и
остаток по каждой позиции. На [`d2ada15`](evidence/expense-d2ada15.json)
сверили обе выдачи через регистры и различили основание отмены при
равных количествах. На [`0527f01`](evidence/expense-0527f01.json) проверили
[быстрый переход к отмене](../../rust/posting-core/README.md#сравнить-возврат-8-м).
На Windows и Linux прошли три запуска в одном окне и [остановки на строке 93](BREAKPOINTS.md#две-остановки-на-одной-строке)
в двух процессах с разными исходниками. На [`9719fbd`](evidence/expense-9719fbd.json)
сверили [разбор каждого шага](../../rust/posting-core/README.md#почему-изменилась-выдача)
по CLI и WebAssembly. На [`8858837`](evidence/retained-dap-8858837.json)
проверили [отзыв доступа при отладке](BREAKPOINTS.md#отзыв-доступа-при-остановке)
в установленном Core. Далее проверить отзыв из окна редактора и
[расхождение путей исполнения](../../rust/posting-core/README.md#где-разошлись-пути)
в автономной форме, рабочей книге и CLI.

В клиенте нужны два способа
работы из формы. В одном варианте расчёт выполняет код BSL, в другом
встроен тот же HTML, что и в автономном примере. Исполнение в клиенте,
настоящие регистры и переход с данными остаются открытыми.

## Что подтверждено и что открыто

[Результаты разработки на 23 декабря 2026, UTC](WORKBENCH.md#поиск-и-проверка-версии)
охватывают поиск, чтение версий, восстановление рабочего места и проверку
файлов. В [повторном прогоне Theia и VSCodium](INDEX-MEASUREMENTS.md#проверка-возврата-в-редактор)
восстановили модуль. Открыты устойчивость при разной нагрузке, выбор оболочки,
фактические входы сборки, исполнение на платформе и остальные критерии реестра.

Для `IDE-INDEX-01` отделили [события без однозначной привязки](INDEX-MEASUREMENTS.md#события-без-привязки).
На 14 формах сверили все 82 строки и их подсказки. В [установленном редакторе](INDEX-MEASUREMENTS.md#проверки-main-на-703e2fe)
проверены переходы и смена снимка на учебном проекте. Для `IDE-SC-07`
[сравнили ответы BSL Language Server](INDEX-MEASUREMENTS.md#сверка-с-bsl-language-server)
с локальными связями Rust. После изменения и отмены сверены 5 104 события.
На [двух общих модулях](WORKBENCH.md#одинаковые-имена-в-общих-модулях)
сверены семь состояний. Проверить [закрытие буфера](WORKBENCH.md#закрытие-одного-модуля)
и подключить пересчёт к редактору. Открыты 20 расхождений по строковым
обработчикам, расширение покрытия форматов и нативное исполнение.

Для [переименования реквизита](METADATA-MIGRATION.md#привязка-к-preview)
в новой схеме отчёта сохраняем идентификатор закрытого предпросмотра.
Проверку на учебных XML и чтение прежних записей проводим отдельно
от проверки миграции на стенде. Для нового [отчёта установки Linux](SNAPSHOT-DIFF.md#приёмка-конкретной-сборки)
также зафиксирована схема 2.

Для `UPDATE-3WAY-01` и `UPDATE-BSL-01` сверены [два сохранения в Windows](INDEX-MEASUREMENTS.md#проверки-main-на-c856c9e).
Для нескольких файлов [план по трём снимкам](THREE-WAY-UPDATES.md#проверка-трёх-снимков-git)
прошёл [проверку установленного редактора и CLI в Windows](INDEX-MEASUREMENTS.md#проверки-main-на-b7954af).
Для Linux добавлена [проверка различий между файлом и функцией](../../rust/semantic-core/README.md#проверка-трёх-снимков-в-установленном-linux-core).
На [`d8e96e5`](INDEX-MEASUREMENTS.md#проверки-main-на-d8e96e5) сверили три сохранённых снимка.
В плане [выбранный модуль](THREE-WAY-UPDATES.md#объект-по-пути-модуля)
связан с объектом и владельцем формы. На [`3e1f918`](INDEX-MEASUREMENTS.md#проверки-main-на-3e1f918)
установленные CLI и Companion в Windows сверили 15 входов и 20 идентификаторов.
Проверены [переименование внутри слоя](THREE-WAY-UPDATES.md#поиск-перенесённого-модуля-по-uuid)
и [изменение описания при прежнем BSL](THREE-WAY-UPDATES.md#модули-изменённого-описания).
Для [перехода в другой слой](THREE-WAY-UPDATES.md#перенос-между-слоями)
проверяются назначение, роль и UUID объекта и владельца. Ветка может
сохранить исходный слой, пока другая меняет его. В [установленном комплекте](INDEX-MEASUREMENTS.md#перенос-между-слоями-в-установленном-редакторе)
сверены 19 путей, 18 входов и 21 идентификатор. В VSCodium на `699f45b`
[возврат к строке Git](evidence/git-return-699f45b.json) сохранил выделение
и несохранённый ввод. Открыты ручная проверка,
происхождение поставки, нативное сравнение, перенос и восстановление.

В исходниках [подтверждено перечитывание сохранённых входов](INDEX-MEASUREMENTS.md#сверка-байтов-в-установленном-комплекте).
Для `IDE-STATE-01` [сверка с отчётом](PROPOSAL-PLATFORM-CHECK.md#сверка-файлов-и-отчёта)
в первом формате ограничена содержимым. Во втором формате храним также
операцию и ревизию. [Контроль одинакового текста](PLATFORM-ACCEPTANCE.md#повторное-сохранение-одинакового-текста)
требует проверки на платформе. Происхождение артефакта, применение
в выбранной базе и исполняемая версия требуют отдельных подтверждений.
Приёмочные статусы реестра сохранены.

- Принятый Core dev19 связан с source `5eee97ea050c9f4c06eaceb4d191f16868fb0141`; Companion 0.1.20 — с release-record commit `d5c4022dfaf413581614875c87df7ab679d87102`. [Квалификация](../../releases/core/0.1.0.dev19/qualification.json), [tag receipt](evidence/companion-0.1.20-tag-20261015.json) и [публичные downloads](evidence/release-dev19-publication-20261015.json) сохраняют свой точный scope. Новый HEAD не подменяет эти байты.
- Приёмка dev19 включает ограниченные Windows installed/Companion→CLI и Linux ZIP/HTTP/Rust/browser сценарии. Она не доказывает новую активацию настоящего редактора, прикладной сценарий на платформе, качество AI, весь Linux/macOS продукт или полную IDE. Более поздний development main имеет отдельную автоматическую editor API-приёмку ниже; опубликованные пакеты она не подменяет.
- Все 24 полных IDE-сценария открыты. Наличие отдельного reader, planner, GUI-среза или unit test не закрывает строку целиком.
- Историческая проверка на собственном примере в версии 8.3.27.2342 имеет положительный round-trip 42/42/43. Реальная ежедневная AI-задача со swallowed exception осталась отрицательной; поздние VM/API contracts не сделали её положительной.
- По подтверждению владельца проекта на 15 октября 2026 **доступного лицензированного стенда с платформой и EDT пока нет**. Реализация и обычный CI продолжаются. Все требующие этого стенда native-gates остаются открытыми; отсутствие runtime не считается успехом или основанием сузить цель.
- Для [source-facts #84](SOURCE-FACTS-REVIEW.md) сохраняются отдельные
  проверки lifecycle/full176/whole-process/source-cohort/installed.
  Черновик остаётся за пределами принятой поставки до их прохождения.

## Текущий блок разработки

В Core добавлен [внутренний выбор библиотеки из снимка](../../rust/platform-research/README.md#выбор-варианта-из-снимка).
Для [сверки макета](../../rust/platform-research/README.md#сверка-объявления-общего-макета)
используем имя и UUID из описания в том же слое. На `8b80152` файлы
[из двух архивов](../../rust/platform-research/README.md#архив-одной-компоненты)
совпали с входами [сравнения Zword](evidence/zword-archive-8b80152.json).
Подтверждён результат по двум экспортам, анализ обеих библиотек неполон.
На `9f1d06e` сверены [возврат результата в один проект](INDEX-MEASUREMENTS.md#возврат-результата-в-один-проект),
отзыв прав и отмена. На [`3eb15ac`](evidence/zword-review-3eb15ac.json)
сравнение повторили. На [`4731a2b` в 18 процессах](INDEX-MEASUREMENTS.md#сколько-стоит-пояснение-zword)
сверили пояснения о полноте списков. Показ результата из BSL и подтверждение
в сеансе открыты. В [установленных редакторах на `8b80152`](evidence/navigation-focus-8b80152.json)
проверен путь до подключения и обратно к выделению
внутри вызова в исходнике снимка. В [двух сериях по 130 повторов](INDEX-MEASUREMENTS.md#перечитывание-без-предварительного-списка)
сохранились выделение и фокус. На `9f1d06e` [первое чтение после перезапуска](INDEX-MEASUREMENTS.md#первое-чтение-после-перезапуска)
ускорило восстановление контекста во всех 12 парах. На `3eb15ac` измерили
[текущий расход памяти по группе](INDEX-MEASUREMENTS.md#текущая-память-процессов-редактора).
На `4731a2b` [первый показ модуля в Theia не подтверждён](INDEX-MEASUREMENTS.md#потеря-фокуса-при-первом-показе).
На `a894df7` [повтор прошёл в двух оболочках](INDEX-MEASUREMENTS.md#возврат-к-правке-в-двух-редакторах),
включая 260 перечитываний и [переход в несохранённом тексте](WORKBENCH.md#возврат-в-несохранённый-текст).
На [`a3a0226`](INDEX-MEASUREMENTS.md#запуск-theia-с-открытой-вкладкой) подтверждены
восстановление с видимой вкладкой и сохранность ввода при её смене.
Открыты обычный запуск без дополнительной задержки и другие размеры.
На `17f0345` [сверены три системы и две сборки Linux](INDEX-MEASUREMENTS.md#одна-таблица-путей-снимка).
Общего снижения RSS для всех способов чтения нет. Для [вызова BSL](../../rust/platform-research/README.md#от-вызова-к-макету)
добавлена [проверка повторного открытия в Core](../../rust/semantic-core/README.md#повторное-открытие-сравнения).
На [`4aee3f9`](evidence/zword-review-4aee3f9.json) повтор проверен в новых
процессах. Открыты реальные форматы выгрузки, возврат из сравнения в IDE
и привязка к сеансу на платформе.

На `8282445` в установленных Theia и VSCodium [активный документ сохранил
фокус](WORKBENCH.md#фокус-при-возврате-к-черновику) вплоть до перечитывания
выбора другого окна. На `6ab2976` проверили [переход из BSL](WORKBENCH.md#переход-из-метода-к-подключению)
и [повторное чтение исходника](INDEX-MEASUREMENTS.md#шесть-перечитываний-одного-исходника).
Один документ удерживается без потери фокуса, пик всей группы Theia при
перезапуске вырос на 8,65 МиБ. На `863a3fe` сверили выделение в двух
оболочках. На `699f45b` [парный замер](INDEX-MEASUREMENTS.md#парные-запуски-редакторов)
подтвердил ускорение перечитывания во всех 12 парах. Открыты время
готовности Theia, проверка с клавиатуры, устойчивость потребления памяти
в длинном сеансе и выбор оболочки.

Этап 1 продолжается. [Измерено пакетное чтение и повторное
открытие индекса](INDEX-MEASUREMENTS.md#пакетное-чтение-и-навигация).
Проверены восстановление конкретного исходника, конфликт двух окон и
отзыв доступа в тестовых профилях. Открыты разные пользователи ОС,
доступность, независимые проекты и выбор оболочки. Для этапов 2–3
следом проверяем входы компилятора на конкретном сохранении, сопоставление
сборки с процессом и фактическую остановку. [Запись сеанса](BREAKPOINTS.md)
уже различает четыре состояния точки останова. Профили базы, хранилища,
пример с расширением и отрицательные нативные случаи остаются в плане.

В [сборке Linux для разработки](PORTABLE-CORE.md#повторное-чтение-из-cli-и-mcp-в-разработке)
CLI и MCP могут использовать Rust при чтении исходника и подготовке
черновика. [Локальная сверка](INDEX-MEASUREMENTS.md#повторные-проверки-снимка-и-черновики)
покрывает повторные проверки каталога. [Серии CI на 1 024 файлах](INDEX-MEASUREMENTS.md#отдельная-проверка-на-1-024-файлах)
подтвердили ускорение и выявили рост пикового RSS в Linux.
На `8282445` [пик RSS чтения и черновика](INDEX-MEASUREMENTS.md#память-при-чтении-одного-файла)
на Linux стал меньше исходного контроля. На `eaf1e81` [пакет из двух файлов](INDEX-MEASUREMENTS.md#пакетное-чтение-выбранных-файлов)
снизил пик с 46,40 до 40,16 МиБ. В [замерах по фазам сеанса](INDEX-MEASUREMENTS.md#где-проходит-время-пакетного-чтения)
на Linux в `863a3fe` преобладает открытие снимка. В [повторе на `e93ede0`](INDEX-MEASUREMENTS.md#из-чего-складывается-время-открытия)
основное время занимают чтение файлов и два обхода каталогов. Для
[двух пользователей Linux](PORTABLE-CORE.md#два-пользователя-linux)
проверена изоляция профилей. На `699f45b` в Linux [чтение 1 МиБ](INDEX-MEASUREMENTS.md#чтение-acl-закрытых-каталогов)
ускорилось во всех шести парах. В [12 парах на `fc938b1`](INDEX-MEASUREMENTS.md#одинаковые-пути-запуска-core)
сохранился рост RSS одного файла при одинаковых путях. На `8aaa0e6`
[после смены таблицы и освобождения записей](INDEX-MEASUREMENTS.md#память-таблицы-атрибутов-снимка)
пик снизился во всех 12 парах на Linux. На `8b80152` [после подключения ZIP](INDEX-MEASUREMENTS.md#цена-подключения-zip-к-core)
модуль вырос на 238 440 байт, направление изменения RSS зависело от путей.
На `9f1d06e` [измерены три платформы](INDEX-MEASUREMENTS.md#два-снимка-в-одном-проекте).
На `3eb15ac` [сборки Linux из двух каталогов различаются](INDEX-MEASUREMENTS.md#влияние-каталога-сборки-linux).
На `4731a2b` при общем корне зависимостей Cargo [модули совпали](INDEX-MEASUREMENTS.md#два-одинаковых-модуля-linux).
Для [одной таблицы путей в Rust](INDEX-MEASUREMENTS.md#одна-таблица-путей-снимка)
требуются совпадение ответов со старым модулем и повторные замеры на трёх системах.
На `9719fbd` [одна команда для 32 XML](INDEX-MEASUREMENTS.md#чтение-32-файлов-на-9719fbd)
выиграла у четырёх в 18 из 18 пар. На установленном Core проверили
[групповую отмену в индексе](WORKBENCH.md#групповая-отмена-правок).
На `8858837` [чтение через MCP](INDEX-MEASUREMENTS.md#стоимость-запроса-через-mcp)
прошло на 64 файлах. В большом проекте срок истёк до публикации снимка.
Проверить создание снимка с одним соединением и повторить чтение
на 1 024 файлах. Открыты [сравнение в редакторе](INDEX-MEASUREMENTS.md#пакетное-чтение-в-редакторе-на-windows)
после сбоя повтора, проверка на других ОС, подтверждение на точных пакетах поставки
и работа разных пользователей ОС с общим проектом.
Состав восьми этапов, 127 требований и 24 сценариев сохраняется.

Исходная сверка разработки на [main 11d2e59](https://github.com/DmitrL-dev/1cai-public/commit/11d2e594400f7464ee22822b3f83d779267cc312).
Учитываем [проверку опубликованного поколения снимка](SNAPSHOT-PUBLICATION-ADR.md),
[пробелы наблюдения](OBSERVER.md), [актуальность отчёта](OWNER-REPORT-STORE.md)
и [восстановление получателя уведомлений](NOTIFICATION-RECEIVER.md).
Это части реализации. Для перехода к полной IDE нужны также привязка фоновых
операций к проекту, проверка на выбранных версиях платформы и установленный комплект.

### Ранее проверенные части

[PR #103 `c9cb31e`](evidence/development-ci-c9cb31e-20261016.json) и независимо
[fresh main `8e7346e`](evidence/development-ci-8e7346e-20261016.json) приняты в
ограниченном development scope; дерево обоих `7a3bdee313084810119633160a1674ee523e2c32`.
Main push: 14/14 checks SUCCESS; Windows 4472 passed / 1108 skipped + 51 passed
subtests, Node 585; Linux Python 3.11 — 4605 passed / 976 skipped, 3.12 —
4604 passed / 977 skipped; GUI 43/963/98 без failures/errors/skips.
Обе фазы настоящего Windows editor API имеют разные PID, cleanup и точные
inventory/runtime bindings. Diagnostic: 38 controls / 42 synthetic episodes,
actual model runs 0; Pages сверены по девяти файлам.

Отдельно приняты exact-source/bytes синтетические Linux installed CLI/MCP kit
scenarios: offline install, source/graph/history, replay и pre-CAS cancellation.
29 locked SDK wheels дают 30 installed distributions / 1082 RECORD payload files
и четыре native imports. Это observed CI inventory, не полная публичная копия venv;
minimum platform, OS-wide airgap и Python 3.12 offline SDK не квалифицированы.
Manifest кандидата сохраняет `accepted:false` / `published:false` /
`candidate:true`; scoped receipt не даёт release authority.

Исторические [Product failure `3cc29c2`](evidence/development-ci-3cc29c2-20261015.json),
[inventory failure `553e1fa`](evidence/development-ci-553e1fa-20261015.json) и
[первый PR #103 `5f7522b`](evidence/development-ci-5f7522b-20261016.json)
сохранены отрицательными. Прежний main `2e2dd4f` Product FAIL не объясняется новым
успехом idle-stop test; историческая root cause остаётся неизвестной.
Реестр ниже сохраняет исходную базу S и все canonical статусы: частичная приёмка
не закрывает полный B07, IDE-сценарий, native/model/human scope или финальный релиз.

| Часть | Проверенная область или source-контракт | Что необходимо принять отдельно |
| --- | --- | --- |
| B01: metadata workbench | Настоящий installed Windows editor API first/restart, navigation, revision Problems, draft/conflict/revocation и recovery в точных `c9` / `8e` | Human keyboard/accessibility, новая поставка, запуск на платформе и полные IDE-сценарии открыты |
| Часть B07/B08: Linux capture и retained source/graph | [PR #102](evidence/development-ci-366db69-20261016.json) и последующие scoped receipts: private bootstrap, scanner, graph/generation, publication CAS, source/history/replay, source SDK и installed CLI | GNU/Linux amd64 новый private project/default base; capture defaults 64 МиБ total / 16 МиБ file / 4096 entries не квалифицируют максимальный workload, metadata/drafts/native/live/macOS или весь B07 |
| Часть B07/B10: Linux offline CLI/MCP | [Exact-source kit](../../scripts/release/OWNED-LINUX-KIT.md) принят на синтетических actual `c9` / `8e` fixtures; original API pins и четыре публичных файла проверены независимо | Каждая новая сборка требует своей проверенной `acceptance.json` source/bytes. Minimum platform, OS-wide airgap, Python 3.12 offline SDK, публикация и полный продукт открыты |
| Часть B07: SNAP-DIFF-01 | [Source-контракт](SNAPSHOT-DIFF.md) и [exact-source CI `c2b6cd2`](evidence/development-ci-c2b6cd2-20261016.json): Linux paired CLI/MCP, общий ранний POSIX budget, installed CLI/SDK pair и Windows regression на синтетических fixtures | Windows CLI legacy, новый MCP common deadline с per-session resources; public macOS закрыт; minimum platform, OS-wide airgap и выпуск открыты |
| Часть B02/B06: TEST-RUN-QUAL-01 | [Source-контракт](TEST-RUN-QUALIFICATION.md): повторная сверка retained YAxUnit JUnit/exit/settings/журналов/inventory/roundtrip в Core, CLI и Companion без исполнения | Exact-source CI новой сборки; настоящие native pass/fail/crash/timeout/no-tests на стенде с платформой и YAxUnit — backlog до появления стенда |
| Часть B06: isolated diagnostic pilot | Broker, frozen inputs, policy adapters, evaluator и terminal-only `model_one_shot` | One-request ablation имеет ноль новых observations; независимый holdout, actual model/native evidence открыты |
| Часть B10: candidate release audit | [Read-only план выпуска](../../scripts/release/RELEASE-PLAN-CONTRACT.md): source/tree/record, bytes, typed claims, 127 ID и шесть OS/role targets | Bound claims не аутентифицируют эксперименты; полные criterion/topology/dependency adapters и stable packaging/publication отсутствуют |

Каждая часть требует квалификации своего итогового SHA. Старые CI, local tests
и существующие receipts не объявляются результатами новой source-сборки.

## Очередь до полного результата

B01–B10 обозначают состав продукта. В [дорожной карте](../../ROADMAP.md#порядок-разработки)
этапы 1–8 задают порядок совместной проверки этих частей. Например, B04 начинается
с поиска на этапе 1, специальные редакторы демонстрируются на этапе 5, а полный
набор форматов входит в итоговую проверку на этапе 8.

| Блок | Состояние | Законченный результат и оставшаяся область |
| --- | --- | --- |
| B01 — проектное рабочее место | В работе | Авторизованный snapshot/metadata/source context → ручной draft → точная диагностика → restart/conflict/recovery в настоящем редакторе. Полные IDE01/06/07/09/24 этим автоматически не закрываются |
| B02 — проект, хранилище и native edit-to-run | Открыт | Target DB/repository identity, lock/commit read-back, worktree/dev-БД coordination, source→artifact→applied DB→runtime; solo/team и AI-off/on parity |
| B03 — отладка | Открыт | Выбранный и закреплённый DAP/backend, auth/subject discovery, source mapping/rebuild/extensions, stack/watch/reconnect на каждой заявленной топологии |
| B04 — метаданные и специальные инструменты | Открыт | UUID/owner/layer, lossless forms/queries/СКД/MXL/resources/extensions/EPF/ERF, отдельные no-op/minimal/native/runtime fixtures |
| B05 — обновления и восстановление данных | Открыт | Supplier old/new/ours, support rules и общий предок, semantic/native final diff, данные/ссылки, partial-apply/crash и проверенный rollback |
| B06 — диагностика и ежедневная AI-задача | Частично в работе | Исследовательский pilot, затем независимый ready-agent/Rust/hybrid benchmark, native witnesses, пользовательский CLI/MCP и реальная семантически верная daily revision |
| B07 — переносимость по операциям | Частично в работе | На PR #102 `366db69` проверен ограниченный Linux/amd64 default-base capture → graph/generation → publication CAS → source/history read: actual Linux, source SDK и installed CLI. Отдельный offline SDK kit требует собственной проверенной `acceptance.json` точных source/bytes. Metadata/drafts/diff, полный workload/OS/arch/process/delivery scope, общий diff budget и live writes остаются открытыми |
| B08 — Observer, source-facts и отчёт владельцу | Открыт | #84 gates, production trust, активный native BSL cancel/recovery, checkpoint/errors/unchanged, доказательный runtime/owner report и notifications |
| B09 — первый результат и измерения | Открыт | Новый пользователь и прерывание; representative cold/warm/start/search/index/edit-to-run/RSS/model-cost с точными corpus/hardware/versions |
| B10 — полный финальный выпуск | Частично в работе | Read-only candidate audit реализован отдельно от release authority; полные критерии и admission adapters, stable-channel packaging, совместимость компонентов, OS/arch/dependencies, exact-source CI и installed/editor/native/model gates, принятые bytes, tag/download/Pages остаются открытыми |

Отсутствующий стенд с платформой и EDT задерживает его реальные native-gates, но не подготовку backend, fixtures, orchestration, UI и обычного CI. Выбор Theia/Companion, DAP и AI-архитектуры требует сравнения и решения; все взаимоисключающие альтернативы одновременно реализовывать не требуется.

[Backlog](BACKLOG.md) классифицирует каждую из 127 строк ровно один раз:
`stand`, `model`, `human`, `platform`, `decision`, `gated`, `dev` или `pr84`.
Классификация не меняет статусы ниже и не закрывает критерии.

## Дополнительные условия по платформе

[Интеграция Zword и исследование платформы](PLATFORM-RESEARCH.md) входят в объём
полного плана. Для каждой строки ниже сохраняем первоначальный критерий
и отдельно проверяем дополнение. В [матрице](PLATFORM-RESEARCH.md#проверки-для-24-сценариев)
указано, что повторить в каждом из 24 сценариев.
[Пример с двумя библиотеками](../../rust/platform-research/README.md)
проверяет узкую часть первого этапа. Все полные критерии дополнений открыты.

| Этап | Существующие требования | Дополнительный результат |
| --- | --- | --- |
| 1 | `IDE-INDEX-01`, `ANALYZER-01`, `IDE-SC-24` | Автономный поиск, переход к библиотеке и проверка происхождения результата Zword. Прерывание не портит снимок и черновик |
| 2 | `IDE-VERSION-01`, `IDE-SC-10`, `IDE-PERMISSION-01` | Протокол опыта с привязкой к фактическому запуску. Отдельные права на наблюдение, файлы и исполнение |
| 3 | `IDE-STATE-02`, `IDE-SC-12`, `IDE-SC-20` | Сверены стек и версия при смене процесса. Нативный кадр требует собственного подтверждения |
| 4 | `IDE-SC-04`, `UPDATE-3WAY-01` | В ревью сохранены общий предок, две версии компоненты, различия окружений и решение по конфликту |
| 5 | `IDE-SC-13`, `IDE-SC-15`, `IDE-SC-18`, `IDE-SC-19` | Опыты редакторов повторены с выбранным слоем и модулем. У каждого формата сохраняется собственная проверка |
| 6 | `FINAL-UPDATES-01`, `IDE-SC-21` | Разделены версии платформы и поставщика. Проверены прогноз регрессий и восстановление на копии |
| 7 | `DIAG-SOURCE-RUNTIME-01`, `DIAG-NATIVE-01`, `OWNER-RUNTIME-01` | Подтверждены источники фактов, пересмотр вывода и приватность. Сравнены результаты человека и агента |
| 8 | `IDE-GATE-01`, `PLATFORM-FINAL-01`, `FINAL-PERF-01`, `FINAL-DELIVERY-MATRIX-01` | Точные пакеты совместимы, установленный путь с Zword и самостоятельный путь без него проверены на целевых машинах |

Перед признанием полного результата нужно связать эти проверки с доказательствами
по соответствующим ID в процедуре приёмки. Текущая [проверка перечня](../../scripts/release/release_contract.py)
контролирует состав реестра. Она не удостоверяет выполнение дополнений.
Неизвестное происхождение модуля, отсутствие разрешения или стенда сохраняют
конкретную проверку открытой. Доступность обычной IDE без анализатора
проверяется независимо и не закрывает интеграцию.

## Требования по этапам

У каждого ID ниже одно основное место проверки. Работу начинаем, как только
доступны входы. Права и восстановление проверяем с первой операции, отладку
расширения — до готовности всех редакторов, переносимость и производительность —
на каждом изменённом маршруте. Проверку командной работы начинаем на этапе 4,
на этапе 7 повторяем с агентом. Пять исторических результатов сохраняют
прежнюю область действия. Полные критерии и статусы остаются в реестре ниже.

| Этап и результат | ID из реестра |
| --- | --- |
| 1 · Рабочее место | `IDE-SC-06`, `IDE-SC-07`, `IDE-SC-09`, `IDE-SC-24`, `IDE-STATE-01`, `IDE-SHELL-01`, `IDE-INDEX-01`, `EDITOR-CURRENT-01`, `ANALYZER-01`, `GUI-IDE-BOUNDARY-01` |
| 1 · Чтение и первая задача | `SNAP-READ-01`, `SNAP-PUB-01`, `SNAP-DIFF-01`, `ROADMAP-01`, `FINAL-ONBOARD-01` |
| 2 · Проект и исполнители | `IDE-SC-01`, `IDE-SC-02`, `IDE-SC-03`, `IDE-SC-10`, `IDE-VERSION-01`, `IDE-BACKEND-01`, `NATIVE-FIXTURE-01`, `EDT-PLAN-01`, `EDT-PLAN-02`, `EDT-PROFILE-01`, `EDT-COMMAND-01` |
| 2 · Запись и восстановление операции | `WORKFLOW-DURABLE-01`, `WORKFLOW-APPLY-01`, `WORKFLOW-MIGRATION-01`, `META-WORKSPACE-01`, `META-GATE-01`, `META-LIVE-01`, `IDE-PERMISSION-01` |
| 3 · Отладка и тесты | `IDE-SC-11`, `IDE-SC-12`, `IDE-STATE-02`, `IDE-SC-20`, `TEST-PROFILE-01`, `TEST-YAXUNIT-01` |
| 4 · Слияние изменений | `IDE-SC-04`, `UPDATE-3WAY-01`, `UPDATE-SEMANTICS-01`, `UPDATE-BSL-01`, `EDT-IDENTITY-01` |
| 5 · Редакторы и форматы | `IDE-SC-08`, `IDE-SC-13`, `IDE-SC-14`, `IDE-SC-15`, `IDE-SC-16`, `IDE-SC-17`, `IDE-SC-18`, `IDE-SC-19`, `CONFIG-MATRIX-01`, `EDT-DESIGN-01` |
| 6 · Обновление и данные | `IDE-SC-05`, `IDE-SC-21`, `ROADMAP-06`, `NATIVE-EXTEND-01`, `META-BUSINESS-01`, `FINAL-UPDATES-01` |
| 7 · Диагностика, начало на этапе 1 | `ROADMAP-02`, `DIAG-CONTEXT-01`, `DIAG-RECEIVER-01`, `DIAG-SOURCE-RUNTIME-01`, `DIAG-HOST-01`, `DIAG-PROTOCOL-01`, `DIAG-REVISION-01`, `DIAG-CHECK-01` |
| 7 · Независимое сравнение и доставка диагностики | `IDE-AI-01`, `DIAG-INDEPENDENT-01`, `DIAG-CONTROLS-01`, `DIAG-FAIRNESS-01`, `DIAG-NATIVE-01`, `DIAG-DELIVERY-01`, `FINAL-DIAG-01` |
| 7 · Человек и агент | `IDE-SC-23`, `REPAIR-CONTRACT-01`, `EDITOR-REPAIR-01`, `DAILY-FROZEN-01`, `DAILY-RED-01`, `DAILY-SEMANTIC-01`, `DAILY-NATIVE-01`, `PERF-LOCAL-01`, `FINAL-AI-01`, `FINAL-SPECTORN-01` |
| 7 · Источники и службы, начало на этапе 1 | `ROADMAP-07`, `SNAP-OBS-01`, `SNAP-OBS-02`, `OBSERVER-SERVICE-01`, `GIT-WATCH-01`, `GIT-TRUST-01`, `GIT-PRODUCTION-01`, `SERVICE-NATIVE-01`, `SERVICE-INSTALL-01`, `FINAL-SOURCE-01` |
| 7 · Отчёт и уведомления | `OWNER-REPORT-01`, `OWNER-STORE-01`, `OWNER-RUNTIME-01`, `OWNER-NOTIFY-01` |
| 8 · ОС и поставка компонентов, начало на этапе 1 | `IDE-SC-22`, `IDE-OS-01`, `ROADMAP-03`, `PORT-RETAINED-01`, `PORT-IDENTITY-01`, `PORT-GATE-01`, `RUST-DELIVERY-01`, `FINAL-PORTABLE-01`, `FINAL-GUI-01`, `FINAL-DELIVERY-MATRIX-01` |
| 8 · Приёмка всего цикла | `IDE-GATE-01`, `IDE-COVERAGE-01`, `PLATFORM-FINAL-01`, `FINAL-NATIVE-01`, `FINAL-EDT-01`, `FINAL-IDE-01`, `ROADMAP-04`, `FINAL-PERF-01` |
| 8 · Выпуск | `ROADMAP-05`, `RELEASE-POLICY-01`, `RELEASE-MILESTONE-01`, `RELEASE-DOC-SWEEP-01`, `FINAL-STABLE-CHANNEL-01` |
| История · сохраняем отдельно | `COMPONENT-CI-19`, `COMPONENT-WIN-19`, `COMPONENT-LINUX-19`, `COMPONENT-PUBLIC-19`, `HIST-NATIVE-20260915` |

## Как читать и обновлять реестр

Колонка «Статус S» фиксирует исходную сверку, а не текущий результат незавершённой ветки. `incomplete` — есть часть реализации или приёмки; `missing` — нет квалифицированной пользовательской реализации; `weak` — есть связанные code/tests/старые records, но недостаточно прямых доказательств; `dependencies` — отдельный prerequisite gate; `contradicted` — фактический результат противоречит желаемому; `proven` — доказана только явно указанная область.

На S: 71 `incomplete`, 9 `missing`, 39 `weak`, 1 `dependencies`, 2 `contradicted`, 5 `proven`. Два `contradicted` ID описывают разные критерии одной старой отрицательной AI-попытки, а не два новых опыта. Пять положительных записей — четыре component gates и одна историческая native-фикстура; **ни одна не закрывает полный финальный релиз**.

Чтобы изменить состояние требования, рядом с ID фиксируют новый source SHA, OS/runtime/fixture, точную команду, executed/skipped/error counts, установленный артефакт и receipt; результат должен покрывать весь критерий. После изменения SHA перепроверяют нужные gates. Синтетический test подтверждает свой контракт, а не подставляет native/model/human acceptance.

Архивные планы/specs сохраняют даты и исходные checked/unchecked. Старый unchecked не означает отсутствие современного кода; старый checked не доказывает новую поставку. Их действующие инварианты остаются в строках ниже; шаги «создать RED», «bump dev14», «publish dev15» не становятся новыми командами. История dev19 — в [датированной сверке](RELEASE-PLAN-20261015.md).

## Реестр 127 требований

Источники каждой строки закреплены за S, поэтому номера строк остаются воспроизводимыми после последующих правок документов.

| ID | Краткий критерий | Статус S | Источник S |
| --- | --- | --- | --- |
| `IDE-SC-01` | Проект и хранилище конфигурации: Подключение к ожидаемой базе и хранилищу; несовместимый формат или доступ дают точную причину без неявной замены конфигурации | incomplete | [IDE-DEVELOPMENT-PLAN.md:202](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L202) |
| `IDE-SC-02` | Захват и помещение объектов: Чужой захват сохранён, scope UUID точен, потеря ответа после commit разрешается read-back | incomplete | [IDE-DEVELOPMENT-PLAN.md:203](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L203) |
| `IDE-SC-03` | Git-ветки и dev-базы: Смена ветки не притворяется обновлением базы; локальные изменения и связь с worktree сохранены | incomplete | [IDE-DEVELOPMENT-PLAN.md:204](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L204) |
| `IDE-SC-04` | Сравнение и трёхстороннее слияние: Выбранные решения совпадают с итоговым native diff; чужие изменения не потеряны | incomplete | [IDE-DEVELOPMENT-PLAN.md:205](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L205) |
| `IDE-SC-05` | Обновление поставщика: Сохранены согласованные доработки, support rules и данные на учебном V1→V2 | incomplete | [IDE-DEVELOPMENT-PLAN.md:206](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L206) |
| `IDE-SC-06` | Поиск всех метаданных: Эталонные имена, синонимы и реквизиты найдены; cold/warm latency и неполнота видимы | incomplete | [IDE-DEVELOPMENT-PLAN.md:207](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L207) |
| `IDE-SC-07` | Ссылки и вызовы: Отличаются text hit, symbol, event и dynamic hypothesis; эталонные связи не потеряны | incomplete | [IDE-DEVELOPMENT-PLAN.md:208](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L208) |
| `IDE-SC-08` | Переименование: Preview совпадает с diff, UUID сохранены, одноимённые посторонние символы неизменны | incomplete | [IDE-DEVELOPMENT-PLAN.md:209](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L209) |
| `IDE-SC-09` | Код и диагностика: Источник диагностики и контекст указаны; false positive не становится автоматической правкой | incomplete | [IDE-DEVELOPMENT-PLAN.md:210](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L210) |
| `IDE-SC-10` | Правка → проверка → сборка → применение → запуск: Ошибка блокирует применение; успешный клиент исполняет ожидаемую ревизию | incomplete | [IDE-DEVELOPMENT-PLAN.md:211](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L211) |
| `IDE-SC-11` | Подключение отладчика: Нужный subject найден; auth, порт, база и исчезновение процесса различимы | missing | [IDE-DEVELOPMENT-PLAN.md:212](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L212) |
| `IDE-SC-12` | Точки останова, стек и значения: Подтверждена правильная строка и ревизия, включая extension; stale не выглядит verified | missing | [IDE-DEVELOPMENT-PLAN.md:213](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L213) |
| `IDE-SC-13` | Управляемые формы: No-op round-trip без смыслового diff; изменение элемента/события проверено native load и runtime | incomplete | [IDE-DEVELOPMENT-PLAN.md:214](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L214) |
| `IDE-SC-14` | Обычные формы: Legacy-форма сохранена без порчи и запущена нужным клиентом; её поддержка не выводится из managed forms | missing | [IDE-DEVELOPMENT-PLAN.md:215](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L215) |
| `IDE-SC-15` | Запросы: Текст, параметры и типы согласованы; эталонный результат получен с заданными правами | missing | [IDE-DEVELOPMENT-PLAN.md:216](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L216) |
| `IDE-SC-16` | СКД: Ресурсы, вычисления, вложенные схемы и варианты сохранены; результат отчёта проверен | missing | [IDE-DEVELOPMENT-PLAN.md:217](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L217) |
| `IDE-SC-17` | MXL и ресурсы: Неизменённые binary hashes сохранены; области, параметры и печатный результат соответствуют примеру | incomplete | [IDE-DEVELOPMENT-PLAN.md:218](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L218) |
| `IDE-SC-18` | Расширения: Применимость и выбранный runtime-слой подтверждены, базовый объект не изменён побочно | incomplete | [IDE-DEVELOPMENT-PLAN.md:219](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L219) |
| `IDE-SC-19` | EPF/ERF: Сборка, запуск и debug относятся к новому digest; контекст базы указан | incomplete | [IDE-DEVELOPMENT-PLAN.md:220](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L220) |
| `IDE-SC-20` | Тесты в IDE: Pass, fail, crash, timeout и no-tests различаются; есть переход к исходнику | incomplete | [IDE-DEVELOPMENT-PLAN.md:221](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L221) |
| `IDE-SC-21` | Схема БД и восстановление: Сбой после load/во время apply даёт известное состояние; восстановление данных проверено | incomplete | [IDE-DEVELOPMENT-PLAN.md:222](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L222) |
| `IDE-SC-22` | Windows/Linux/macOS: Каждый заявленный OS/arch/toolchain маршрут принят отдельно, включая пути и кодировки | incomplete | [IDE-DEVELOPMENT-PLAN.md:223](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L223) |
| `IDE-SC-23` | Люди и агенты: Solo/team и agent-off/on сохраняют ручной путь и не перезаписывают чужую ревизию | incomplete | [IDE-DEVELOPMENT-PLAN.md:224](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L224) |
| `IDE-SC-24` | Долгие операции: Успех имеет postcondition; canceled и outcome-unknown переживают перезапуск без слепого retry | incomplete | [IDE-DEVELOPMENT-PLAN.md:225](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L225) |
| `IDE-STATE-01` | Разделить исходник/редактор, собранный артефакт и применённую БД; save/build/apply — разные переходы. | incomplete | [IDE-DEVELOPMENT-PLAN.md:185–188](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L185-L188) |
| `IDE-STATE-02` | Привязать requested/resolved и pending/bound/rejected/stale breakpoint к исполняемой ревизии. | incomplete | [IDE-DEVELOPMENT-PLAN.md:152–153](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L152-L153) |
| `IDE-GATE-01` | Принять матрицу фикстур, no-op/minimal diff, native-цепочку, отрицательные ветки и установленный комплект. | incomplete | [IDE-DEVELOPMENT-PLAN.md:249](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L249) |
| `IDE-OS-01` | Квалифицировать IDE-клиент и исполнитель отдельно по ОС, архитектуре и локальной/удалённой топологии. | incomplete | [IDE-DEVELOPMENT-PLAN.md:241–247](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L241-L247) |
| `IDE-VERSION-01` | Фиксировать полный номер сборки платформы 8.3.27, EDT 2026.1.3, Java, плагины и workspace; test-версии проверять отдельно. | incomplete | [IDE-DEVELOPMENT-PLAN.md:229–232](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L229-L232) |
| `FINAL-ONBOARD-01` | Измерить первый результат нового пользователя и восстановление после прерывания. | incomplete | [RELEASE-PLAN-20261015.md:18](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L18) |
| `FINAL-IDE-01` | Завершить все 24 IDE-сценария и подтвердить выбранную оболочку, storage/search/debug и AI benchmark. | incomplete | [RELEASE-PLAN-20261015.md:19](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L19) |
| `FINAL-AI-01` | Получить новый семантически верный ежедневный результат модели с независимой функциональной проверкой. | incomplete | [RELEASE-PLAN-20261015.md:20](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L20) |
| `FINAL-NATIVE-01` | Принять заявленные формы, runtime, конфигурации и восстановление новой установленной поставкой. | incomplete | [RELEASE-PLAN-20261015.md:22](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L22) |
| `FINAL-EDT-01` | Принять представительную матрицу EDT-объектов и конфигураций новой установленной поставкой. | incomplete | [RELEASE-PLAN-20261015.md:23](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L23) |
| `FINAL-DIAG-01` | Выполнить независимый diagnostic benchmark, native probes и пользовательский CLI/MCP-сценарий. | incomplete | [RELEASE-PLAN-20261015.md:24](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L24) |
| `FINAL-PORTABLE-01` | Довести заявленный Linux/macOS маршрут: retained snapshots, capture, процессы, recovery; затем live apply. | incomplete | [RELEASE-PLAN-20261015.md:25](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L25) |
| `FINAL-GUI-01` | Довести рабочее место IDE и отдельно принять Windows/macOS GUI. | incomplete | [RELEASE-PLAN-20261015.md:26](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L26) |
| `FINAL-UPDATES-01` | Принять общий предок, semantic merge, supplier workflow, обновление БД и IDE04/05. | incomplete | [RELEASE-PLAN-20261015.md:27](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L27) |
| `FINAL-SOURCE-01` | Отдельно закрыть lifecycle-конфликт #84, full176/whole-process, source cohort и installed-wheel gate. | dependencies | [RELEASE-PLAN-20261015.md:28](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L28) |
| `FINAL-PERF-01` | Опубликовать представительные cold/warm и ресурсные замеры без обещания универсального ускорения. | incomplete | [RELEASE-PLAN-20261015.md:29](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L29) |
| `FINAL-SPECTORN-01` | Если защищённый маршрут Spectorn включается в продукт, квалифицировать его отдельно от direct Ollama. | incomplete | [RELEASE-PLAN-20261015.md:29](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L29) |
| `COMPONENT-CI-19` | CI точного Core source C принят только для компонентного prerelease dev19. | proven (component) | [RELEASE-PLAN-20261015.md:53–54](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L53-L54) |
| `COMPONENT-WIN-19` | Принят Windows kit: offline/MCP и Companion→installed CLI; настоящий GUI редактора этим не принят. | proven (component) | [RELEASE-PLAN-20261015.md:55–56](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L55-L56) |
| `COMPONENT-LINUX-19` | Принят ограниченный Linux installed ZIP/HTTP/Rust/browser маршрут dev19. | proven (component) | [RELEASE-PLAN-20261015.md:57–58](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L57-L58) |
| `COMPONENT-PUBLIC-19` | Десять публичных файлов компонентных выпусков сверены анонимной загрузкой. | proven (component) | [RELEASE-PLAN-20261015.md:69–71](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L69-L71) |
| `ROADMAP-01` | Понятный первый результат из чистого окружения с измерением времени и восстановлением. | incomplete | [ROADMAP.md:54](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/ROADMAP.md#L54) |
| `ROADMAP-02` | Проверяемое рассуждение о поведении платформы, независимые факты и честное «недостаточно данных». | incomplete | [ROADMAP.md:74](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/ROADMAP.md#L74) |
| `ROADMAP-03` | Переносимость по операциям с отдельными identity/IO/process/delivery адаптерами. | incomplete | [ROADMAP.md:98](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/ROADMAP.md#L98) |
| `ROADMAP-04` | Измерения, затем оптимизация реального bottleneck без ослабления проверок. | incomplete | [ROADMAP.md:143](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/ROADMAP.md#L143) |
| `ROADMAP-05` | Надёжный выпуск, точные установленные байты и проверяемый ежедневный цикл. | incomplete | [ROADMAP.md:163](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/ROADMAP.md#L163) |
| `ROADMAP-06` | Метаданные и обновления с сохранением доработок, данных и восстановлением. | incomplete | [ROADMAP.md:182](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/ROADMAP.md#L182) |
| `ROADMAP-07` | Непрерывный доказательный аудит владельцу и отдельно квалифицированные интеграции. | incomplete | [ROADMAP.md:226](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/ROADMAP.md#L226) |
| `SNAP-PUB-01` | Сохранить атомарную видимость публикации, CAS, права, immutable generation и точные receipts. Добавлена [ограниченная проверка точного зарегистрированного поколения](SNAPSHOT-PUBLICATION-ADR.md#exact-generation-verification-development-source) и [installed CLI gate](SNAPSHOT-PUBLICATION-ADR.md#installed-cli-generation-diagnostics-development-gate) и [MCP transport/installed SDK gate](SNAPSHOT-PUBLICATION-ADR.md#mcp-generation-diagnostics-development-gate); добавлена [cooperative отмена Windows Core/MCP и installed SDK gate](SNAPSHOT-PUBLICATION-ADR.md#windows-cooperative-publication-cancellation-development-source) до write transaction с точным late-commit replay; добавлен [gate двух живых publisher-процессов](SNAPSHOT-PUBLICATION-ADR.md#two-live-publisher-processes-development-gate): exact replay, head/operation conflicts, оба порядка победителя и installed Windows/Linux CLI; lifecycle/exclusivity и полный критерий остаются открытыми. | incomplete | [SNAPSHOT-PUBLICATION-ADR.md:1–12](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/SNAPSHOT-PUBLICATION-ADR.md#L1-L12) |
| `SNAP-OBS-01` | Довести службу capture, scheduler и отчёты качества за пределами исторического snapshot diff. | incomplete | [SNAPSHOT-OBSERVER-PLAN.md:9–10](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/SNAPSHOT-OBSERVER-PLAN.md#L9-L10) |
| `SNAP-OBS-02` | Хранить checkpoint Observer, показывать пропуски/ошибки и не анализировать неизменённый вход повторно. | incomplete | [SNAPSHOT-OBSERVER-PLAN.md:39–41](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/SNAPSHOT-OBSERVER-PLAN.md#L39-L41) |
| `NATIVE-FIXTURE-01` | Повторить owned ИБ good/bad/repaired BSL, load/check/update/run/dump с UUID/байтами и владением процессами. | incomplete | [NATIVE-PLATFORM-PLAN.md:23](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NATIVE-PLATFORM-PLAN.md#L23) |
| `NATIVE-EXTEND-01` | Принять положительные/отрицательные формы, бизнес-логику, supplier update и rollback. | incomplete | [NATIVE-PLATFORM-PLAN.md:38–42](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NATIVE-PLATFORM-PLAN.md#L38-L42) |
| `REPAIR-CONTRACT-01` | Сохранить bounded one-request parser, durable revision/receipt, независимый анализ и recovery. | incomplete | [LOCAL-REPAIR-PLAN.md:9–10](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/LOCAL-REPAIR-PLAN.md#L9-L10) |
| `EDT-PLAN-01` | Закрепить административный EDT profile, runtime hashes, workspace/process boundaries и права. | incomplete | [EDT-ADAPTER-PLAN.md:7–11](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/EDT-ADAPTER-PLAN.md#L7-L11) |
| `EDT-PLAN-02` | Изолировать EDT workspace и owned process; одноразовый секрет и revalidation вокруг внешних действий. | incomplete | [EDT-ADAPTER-PLAN.md:1–12](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/EDT-ADAPTER-PLAN.md#L1-L12) |
| `EDT-DESIGN-01` | Довести D1/D2: объект/реквизит/форма, native/data-проверки и UUID-preserving undo без GUI Конфигуратора. | incomplete | [EDT-METADATA-DESIGN.md:1](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/EDT-METADATA-DESIGN.md#L1) |
| `WORKFLOW-DURABLE-01` | Хранить typed run intent, точные bindings, terminal result/receipt и CAS; не принимать manual report за trusted run. | incomplete | [WORKFLOW-STATE-ADR.md:43](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/WORKFLOW-STATE-ADR.md#L43) |
| `WORKFLOW-APPLY-01` | Apply требует durable runs, точный proposal/head, одноразовый approval, intent и post-read; undo сохраняет чужую правку. | incomplete | [WORKFLOW-STATE-ADR.md:110–116](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/WORKFLOW-STATE-ADR.md#L110-L116) |
| `WORKFLOW-MIGRATION-01` | Явная verified-backup миграция сохраняет refs/hash/history; проверить crash/corrupt/revoke/concurrent/read-back. | incomplete | [WORKFLOW-STATE-ADR.md:91](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/WORKFLOW-STATE-ADR.md#L91) |
| `DAILY-SEMANTIC-01` | Исправление swallowed exception должно пройти независимую семантическую проверку, а не только BSL clean. | contradicted | [DAILY-DEVELOPMENT-ACCEPTANCE.md:1–12](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/DAILY-DEVELOPMENT-ACCEPTANCE.md#L1-L12) |
| `DAILY-FROZEN-01` | Зафиксировать входы и выбранную revision; отдельный owned output, точные receipts и полный raw evidence. | incomplete | [DAILY-SEMANTIC-CONTRACTS.md:17](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/DAILY-SEMANTIC-CONTRACTS.md#L17) |
| `DAILY-NATIVE-01` | Выполнить реальный сценарий в редакторе с моделью и платформой с JUnit/exit/settings/logs и roundtrip выбранной revision. | incomplete | [DAILY-SEMANTIC-CONTRACTS.md:42](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/DAILY-SEMANTIC-CONTRACTS.md#L42) |
| `EDITOR-CURRENT-01` | Принять новую установленную активацию редактора, задачу и restart отдельно от старого tiny-edit опыта. | incomplete | [OPEN-EDITOR-ACCEPTANCE.md:1–12](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/OPEN-EDITOR-ACCEPTANCE.md#L1-L12) |
| `EDITOR-REPAIR-01` | Принять текущий repair UI, реальные команды/диалоги, cancel/missing-ack/recovery и семантический результат. | incomplete | [EDITOR-REPAIR-ACCEPTANCE.md:1–12](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/EDITOR-REPAIR-ACCEPTANCE.md#L1-L12) |
| `CONFIG-MATRIX-01` | Явно принять object/format/extension матрицу; parsing не доказывает поддержку неизвестной семантики и .cf/.cfe. | incomplete | [CONFIGURATION-COMPATIBILITY.md:78](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/CONFIGURATION-COMPATIBILITY.md#L78) |
| `HIST-NATIVE-20260915` | Историческая проверка на собственном примере в версии 8.3.27.2342: good→reject→repair, runtime 42/42/43, UUID сохранены. | proven (история) | [PLATFORM-ACCEPTANCE.md:3–5](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/PLATFORM-ACCEPTANCE.md#L3-L5) |
| `PORT-RETAINED-01` | Реализовать безопасное retained чтение по ОС: no-follow/path-swap/special/concurrency, integrity и lifetime. | weak | [PORTABLE-CORE.md:76](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/PORTABLE-CORE.md#L76) |
| `PORT-IDENTITY-01` | Доверенная identity установки/UID, private durable publication, без молчаливого переноса прав между машинами. | weak | [PORTABLE-CORE.md:45](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/PORTABLE-CORE.md#L45) |
| `PORT-GATE-01` | CLI/MCP/editor/service/native явно сообщают поддержку; unsupported отказывает до побочных эффектов. | weak | [PLATFORM-SUPPORT.md:51–54](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/PLATFORM-SUPPORT.md#L51-L54) |
| `GUI-IDE-BOUNDARY-01` | Не смешивать read-only ZIP jobs со SnapshotRef/drafts/merge/apply/native; IDE имеет отдельный lifecycle. | weak | [LOCAL-GUI.md:10](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/LOCAL-GUI.md#L10) |
| `RUST-DELIVERY-01` | Принять helper digest/session/лимиты/integrity и installed Rust input delivery; не объявлять полной Rust-переписью. | weak | [RUST-INPUT-CORE.md:14](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RUST-INPUT-CORE.md#L14) |
| `UPDATE-3WAY-01` | Typed three-way plan с известным base, явными конфликтами, сохранением чужой работы и native-проверкой. | weak | [THREE-WAY-UPDATES.md:1](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/THREE-WAY-UPDATES.md#L1) |
| `UPDATE-SEMANTICS-01` | Явные owner/UUID/resource/namespace правила; неизвестная shape блокирует semantic merge. | weak | [METADATA-THREE-WAY-SEMANTICS.md:66](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/METADATA-THREE-WAY-SEMANTICS.md#L66) |
| `UPDATE-BSL-01` | BSL three-way связан с точным source/block и ожидаемым diff; конфликт не становится guessed merge. | weak | [BSL-THREE-WAY.md:1](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/BSL-THREE-WAY.md#L1) |
| `META-LIVE-01` | Live write связан с approval/source/preview/UUID/hash/rights, intent/read-back; чужая правка блокирует undo. | weak | [METADATA-LIVE-APPLY.md:71](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/METADATA-LIVE-APPLY.md#L71) |
| `META-BUSINESS-01` | Проверить реальные данные при metadata migration/schema restore и отрицательный UUID-control. | weak | [METADATA-NATIVE-BUSINESS.md:24](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/METADATA-NATIVE-BUSINESS.md#L24) |
| `META-WORKSPACE-01` | Owned materialization/CAS/backup, durable reconciliation/restart и сохранность посторонних файлов. | weak | [METADATA-WORKSPACE.md:8](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/METADATA-WORKSPACE.md#L8) |
| `META-GATE-01` | Связанные candidate/native/check evidence сами по себе не дают права apply; нужен отдельный effects gate. | weak | [METADATA-APPLY-GATE.md:9](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/METADATA-APPLY-GATE.md#L9) |
| `EDT-IDENTITY-01` | EDT UUID/owner/layer не выводятся из path/FQN; непонятный inventory блокирует materialization. | weak | [EDT-IDENTITY-THREE-WAY.md:8](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/EDT-IDENTITY-THREE-WAY.md#L8) |
| `EDT-PROFILE-01` | Закрепить Java/plugins/runtime, регистрацию/version/revoke, bounded local endpoint/secret и owned process. | weak | [EDT-PROFILES.md:54](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/EDT-PROFILES.md#L54) |
| `EDT-COMMAND-01` | EDT-команда имеет prerequisites/backend-result/postcondition и exclusive workspace; модель не выбирает executable. | weak | [EDT-COMMAND-BOUNDARY.md:6](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/EDT-COMMAND-BOUNDARY.md#L6) |
| `SNAP-READ-01` | Проверять snapshot bytes/graph/provenance, права, bounded output и integrity при завершении сессии. | weak | [SNAPSHOT-READ-SESSIONS.md:20](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/SNAPSHOT-READ-SESSIONS.md#L20) |
| `SNAP-DIFF-01` | Diff привязан к project/principal/snapshot pair/cursor/page; head не влияет, tamper/revoke дают отказ. | weak | [SNAPSHOT-DIFF.md:1](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/SNAPSHOT-DIFF.md#L1) |
| `OBSERVER-SERVICE-01` | Checkpointed capture/analysis с unchanged/error/retry/restart и минимальными полномочиями владельца. | weak | [OBSERVER.md:49](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/OBSERVER.md#L49) |
| `GIT-WATCH-01` | Один анализ нового commit, точный tree, durable retry/interruption и отдельное source evidence. | weak | [GIT-WATCHER.md:1](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/GIT-WATCHER.md#L1) |
| `GIT-TRUST-01` | Связать registered source/tree/manifest и безопасный Git identity; service trust квалифицировать отдельно. | weak | [GIT-SNAPSHOT-EVIDENCE.md:1](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/GIT-SNAPSHOT-EVIDENCE.md#L1) |
| `SERVICE-NATIVE-01` | Реальный native service lifecycle, owned cancellation/reaping; SCM fixtures не заменяют приёмку. | weak | [SERVICE-HOST.md:3](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/SERVICE-HOST.md#L3) |
| `SERVICE-INSTALL-01` | Явная безопасная install/update/uninstall: identity/rights/process ownership, cleanup и recovery. | weak | [SERVICE-INSTALLER.md:35](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/SERVICE-INSTALLER.md#L35) |
| `OWNER-REPORT-01` | Отчёт владельцу указывает sources/date/coverage/gaps и отделяет source metrics от реальных бизнес-данных. | weak | [OWNER-REPORT.md:1](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/OWNER-REPORT.md#L1) |
| `OWNER-STORE-01` | Immutable owner evidence с retained IO, правами, freshness/digests и ограниченным раскрытием. | weak | [OWNER-REPORT-STORE.md:43](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/OWNER-REPORT-STORE.md#L43) |
| `OWNER-RUNTIME-01` | Runtime evidence подтверждает identity/context/freshness/privacy; финансовые значения не выводятся из кода. | weak | [RUNTIME-SOURCE.md:10](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RUNTIME-SOURCE.md#L10) |
| `OWNER-NOTIFY-01` | Идемпотентная доставка с проверкой прав, transport failure/retry и private receipts. | weak | [NOTIFICATION-DELIVERY.md:31](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NOTIFICATION-DELIVERY.md#L31) |
| `TEST-PROFILE-01` | Закрепить corpus/runtime/selection/test-copy и trusted executor/report; skip-only не является passed. | weak | [TEST-PROFILES.md:36](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/TEST-PROFILES.md#L36) |
| `TEST-YAXUNIT-01` | Реальные запуски YAxUnit на платформе pass/fail/crash/timeout/no-tests связаны с source/candidate/result. | weak | [YAXUNIT-PLATFORM-PROFILE.md:39](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/YAXUNIT-PLATFORM-PROFILE.md#L39) |
| `ANALYZER-01` | Закрепить analyzer version и source/candidate hash; unavailable/partial report не становится clean. | weak | [ANALYZER-ADAPTERS.md:10](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/ANALYZER-ADAPTERS.md#L10) |
| `PERF-LOCAL-01` | Измерить реальные editor/model requests/context/cost/latency на корректной задаче и frozen inputs. | weak | [LOCAL-AGENT-PERFORMANCE.md:47](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/LOCAL-AGENT-PERFORMANCE.md#L47) |
| `IDE-AI-01` | Сравнить ready-agent, Rust и hybrid на одинаковых facts/tools/budgets/known truth до выбора архитектуры. | incomplete | [IDE-DEVELOPMENT-PLAN.md:92–110](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L92-L110) |
| `IDE-SHELL-01` | Theia/Companion spike на одном сценарии: LSP/DAP/extensions/start/RSS/packaging/update/accessibility. | incomplete | [IDE-DEVELOPMENT-PLAN.md:112–122](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L112-L122) |
| `IDE-INDEX-01` | Разделить Designer XML/EDT, сохранить unknown/binary/no-op и проверить incremental metadata/BSL index. | incomplete | [IDE-DEVELOPMENT-PLAN.md:124–135](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L124-L135) |
| `IDE-BACKEND-01` | Версионированные Designer batch/AgentMode/ibcmd/EDT CLI с prerequisites/journal/postcondition и exclusive workspace. | incomplete | [IDE-DEVELOPMENT-PLAN.md:137–153](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L137-L153) |
| `IDE-PERMISSION-01` | Общие typed manual/agent операции, отдельные права, shared-DB queue, revalidation/read-back; без CLI-обхода. | incomplete | [IDE-DEVELOPMENT-PLAN.md:155–166](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L155-L166) |
| `IDE-COVERAGE-01` | Каждый forms/query/СКД/MXL/extension/EPF/ERF/supplier/build/test/deploy/recovery имеет собственную приёмку. | incomplete | [IDE-DEVELOPMENT-PLAN.md:168–175](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/IDE-DEVELOPMENT-PLAN.md#L168-L175) |
| `DIAG-CONTEXT-01` | Method availability связан с call edge/module flags/preprocessor/client/server/compiled copy; неизвестное остаётся unknown. | weak | [NARROW-DIAGNOSTICS-PLAN.md:39–51](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NARROW-DIAGNOSTICS-PLAN.md#L39-L51) |
| `DIAG-RECEIVER-01` | Typed receiver type/shape отличает query column/structure key/runtime attr; без getter/business/query replay. | weak | [NARROW-DIAGNOSTICS-PLAN.md:53–71](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NARROW-DIAGNOSTICS-PLAN.md#L53-L71) |
| `DIAG-SOURCE-RUNTIME-01` | Независимо подтвердить identity/build/context/source completeness; old session/extension/export остаются альтернативами. | weak | [NARROW-DIAGNOSTICS-PLAN.md:73–87](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NARROW-DIAGNOSTICS-PLAN.md#L73-L87) |
| `DIAG-HOST-01` | Bounded networkless Rust и trusted permission/revision-bound host; kernel не разрешает native/write. | missing | [NARROW-DIAGNOSTICS-PLAN.md:89–115](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NARROW-DIAGNOSTICS-PLAN.md#L89-L115) |
| `DIAG-PROTOCOL-01` | Версионированные Case/Scope/Fact/Provenance/Check/Result, opaque tokens, private maps и защита чувствительных данных. | weak | [NARROW-DIAGNOSTICS-PLAN.md:117–149](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NARROW-DIAGNOSTICS-PLAN.md#L117-L149) |
| `DIAG-REVISION-01` | Freshness/conflict/supersession/retraction пересчитываются; timeout не опровержение, negative не переносится между sessions. | weak | [NARROW-DIAGNOSTICS-PLAN.md:151–169](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NARROW-DIAGNOSTICS-PLAN.md#L151-L169) |
| `DIAG-CHECK-01` | Детерминированный полезный check, prerequisites/consent/cumulative budget, bounded request и явный stop. | weak | [NARROW-DIAGNOSTICS-PLAN.md:170–200](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NARROW-DIAGNOSTICS-PLAN.md#L170-L200) |
| `DIAG-INDEPENDENT-01` | Закрытый synthetic catalog и frozen family-separated holdout с независимой truth/criteria/baselines; без oracle leakage. | incomplete | [NARROW-DIAGNOSTICS-PLAN.md:204–246](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NARROW-DIAGNOSTICS-PLAN.md#L204-L246) |
| `DIAG-CONTROLS-01` | Counterfactual/unknown/replay/revoke/stale/conflict/privacy controls и заранее фиксированные safety/utility метрики. | incomplete | [NARROW-DIAGNOSTICS-PLAN.md:247–278](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NARROW-DIAGNOSTICS-PLAN.md#L247-L278) |
| `DIAG-NATIVE-01` | Квалифицировать source-fact/native witness adapters на точной сборке платформы: old/fresh session, extensions и unrelated edit. | missing | [NARROW-DIAGNOSTICS-PLAN.md:280–292](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NARROW-DIAGNOSTICS-PLAN.md#L280-L292) |
| `DIAG-DELIVERY-01` | После A/B — permission-bound CLI/MCP/draft receipts, revision/cancel/restart/revoke и installed OS/native-квалификация. | missing | [NARROW-DIAGNOSTICS-PLAN.md:294–301](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NARROW-DIAGNOSTICS-PLAN.md#L294-L301) |
| `DAILY-RED-01` | Сохранить отрицательный swallowed-exception результат; новый кандидат обязан передавать исключение, а не просто Сообщить. | contradicted | [DAILY-DEVELOPMENT-ACCEPTANCE.md:9–30](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/DAILY-DEVELOPMENT-ACCEPTANCE.md#L9-L30) |
| `PLATFORM-FINAL-01` | Native-роль охватывает заявленные формы/business/supplier/data-backup/rollback/client-server/versions. | incomplete | [PLATFORM-ACCEPTANCE.md:57–83](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/PLATFORM-ACCEPTANCE.md#L57-L83) |
| `RELEASE-POLICY-01` | Готовый сценарий+tests+docs одним блоком; remote checkpoint ради CI допустим, независимый PR — squash. | weak | [AGENTS.md:35–44](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/AGENTS.md#L35-L44) |
| `RELEASE-MILESTONE-01` | Совместимый Core/Companion milestone; bump только изменённого компонента, receipts — после реальных bytes/публикации. | weak | [AGENTS.md:49–62](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/AGENTS.md#L49-L62) |
| `RELEASE-DOC-SWEEP-01` | До final push проверить все current version claims; сохранять history/evidence/source/tag неизменными. | weak | [AGENTS.md:71–80](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/AGENTS.md#L71-L80) |
| `FINAL-STABLE-CHANNEL-01` | После полной готовности реализовать explicit stable version/tag/manifest channel; prerelease flags не обходят gates. | missing | [ROADMAP.md:237](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/ROADMAP.md#L237) |
| `FINAL-DELIVERY-MATRIX-01` | Для каждого заявленного OS/arch-компонента довести dependencies/offline/install/update/uninstall/migration/cancel/recovery. | incomplete | [PLATFORM-SUPPORT.md:53–54](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/PLATFORM-SUPPORT.md#L53-L54) |
| `GIT-PRODUCTION-01` | Выбрать production trust policy; реально прервать активный native BSL с raw report, сохранностью sources и recovery. | incomplete | [RELEASE-PLAN-20261015.md:28](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/RELEASE-PLAN-20261015.md#L28) |
| `DIAG-FAIRNESS-01` | Broker допускает все legal checks независимо от Rust one-step filter; двухшаговый solvable case не путать с budget limit. | incomplete | [NARROW-DIAGNOSTICS-PLAN.md:204–246](https://github.com/DmitrL-dev/1cai-public/blob/f287412502e1af514bf00e8f894779048c18c675/docs/product/NARROW-DIAGNOSTICS-PLAN.md#L204-L246) |

## Оставшиеся внешние условия

- Лицензированный стенд с точными сборками платформы и EDT и owned test bases для нового native, debugger, data/rollback и object/runtime matrix. Сейчас недоступны.
- Квалификация закреплённого editor host связывает точные Core/VSIX/BSL bytes с activation/restart/recovery/Problems; keyboard/accessibility и запуск на платформе остаются отдельными gates.
- Реальный выбранный model endpoint и независимый frozen holdout с разрешёнными fixtures/лицензиями для сравнения policies и новой daily AI-задачи.
- Настоящие заявленные Windows/Linux/macOS/arch/filesystem топологии; обычные hosted Windows SCM/Git checks не являются прикладной сценарий на платформе.
- Независимый новый пользователь для первого результата и времени; automated offline install этого не заменяет.

Разработка идёт готовыми пользовательскими блоками: функция, tests и инструкции вместе; проверочные remote commits допустимы ради CI. Независимый готовый PR по умолчанию squash, зависимая цепочка или явное указание человека — обычный merge. Версии/tag не создаются для каждого PR. Служебные qualification/publication records появляются после фактических bytes/публикации и объединяются с post-release docs; прежние принятые records, теги и assets неизменны.

[Дорожная карта](../../ROADMAP.md) · [Матрица IDE24](IDE-DEVELOPMENT-PLAN.md) · [Текущая опубликованная поставка](READINESS.md) · [Правила выпуска](../../scripts/release/README.md)
