# Состояние публичной поставки

[Скачать опубликованную пару](#текущая-опубликованная-пара--core-dev19--companion-0120) · [Первый запуск](../../GETTING_STARTED.md) · [Испытания ветки разработки](WORKBENCH.md) · [Будущая IDE](PRODUCT.md)

Текущая цель — **полный финальный релиз с реализацией всех планов**.
[Единый план и реестр](FULL-FINAL-PLAN.md) сохраняет 127 требований и все
24 сквозных IDE-сценария.

## Статус разработки 30 декабря 2026, UTC

[Самостоятельная платформа](INDEPENDENT-RUNTIME.md) включена в полный план.
На [`a3a0226`](evidence/expense-a3a0226.json) в двух сборках совпал HTML учебной
накладной. В трёх процессах Chromium без сети и в CLI повторены десять
команд. В опубликованную пару накладная не входит. Доступа к базе
и испытания в исходной среде не было. На [`69bdfd0`](https://github.com/DmitrL-dev/1cai-public/actions/runs/52713729411)
прошли 24 теста Rust и две сборки, проверка синтаксиса прервалась при
загрузке ANTLR. На [`f8ea370`](https://github.com/DmitrL-dev/1cai-public/actions/runs/52719127367)
прошли синтаксис, расчёт и восстановление журнала. Отправку из изолированного
окна заблокировал браузер. Переносимость этой сборки не проверена.
На [`988653d`](https://github.com/DmitrL-dev/1cai-public/actions/runs/52728644780)
прошли [запись выполнения и обороты в CLI](INDEPENDENT-RUNTIME.md#первый-документ).
В браузере сработали клик и Enter. Из-за ошибок автоматического фокуса
проверка прервана, остальные браузеры пропущены.

На [`4bba4a4`](evidence/expense-4bba4a4.json) пройдены четыре из шести
[заданий по накладной](https://github.com/DmitrL-dev/1cai-public/actions/runs/52742818303).
В CLI двух систем совпали [квитанция](../../rust/posting-core/README.md#квитанция-расчёта),
история и регистр. Открытие диалогов и возврат фокуса в `Workbook`
подтверждены в изолированном фрейме Chromium. Переносимость подтверждена
для Firefox на Linux и Chromium на Windows. В Linux Chromium обнаружил
переполнение панели отладки на 9 пикселей, WebKit не открыл файл.
Исправления и перепроведение накладной требуют новой проверки.

В [Windows на `4bba4a4`](evidence/workbench-4bba4a4.json) прошли
5 435 тестов, пропущены 1 519. Ещё 51 вложенная проверка учтена отдельно.
В [Product checks](https://github.com/DmitrL-dev/1cai-public/actions/runs/52742818386)
прошли семь задач из восьми. [Сравнение Zword](evidence/zword-review-4bba4a4.json)
без редактора прошло. В [задании с редактором](https://github.com/DmitrL-dev/1cai-public/actions/runs/52742818386/job/163255993226)
на Ubuntu 22.04 `jq` отказался разбирать фильтр с `$module`. До открытия
окна дело не дошло. В исходниках аргумент переименован.

В [Linux на `4bba4a4`](evidence/installed-linux-4bba4a4.json) прошли
5 839 тестов с Python 3.11 и 5 838 с Python 3.12. Пропущены 1 116 и 1 117.
Отдельно учтены по 53 вложенные проверки. В адресных наборах прошли
по 326 с одним пропуском. [Проверка пакета и индекса](INDEX-MEASUREMENTS.md#четыре-чтения-и-один-пакет-на-двух-версиях-python)
относится к тестовым данным и точным байтам сборки для разработки.

На [`988653d` в Windows](evidence/workbench-988653d.json) прошли 5 429 тестов,
пропущено 1 495, ещё 51 вложенная проверка учтена отдельно.
[Product checks](https://github.com/DmitrL-dev/1cai-public/actions/runs/52728644789)
прошли целиком. При отказе Core скрылись исходник, черновик и сравнение.
В [опыте Zword](evidence/editor-review-988653d.json) совпали ответы на
двух сборках WASM под Node.

В [Linux на той же ревизии](evidence/installed-linux-988653d.json) на Python
3.11 и 3.12 прошли 5 809 и 5 808 тестов. Пропущены 1 116 и 1 117,
отдельно учтены по 53 вложенные проверки. В адресных наборах прошли
по 326 с одним пропуском. Сверены [210 файлов архива](evidence/offline-linux-988653d.json)
и [восстановление отдельного модуля](evidence/installed-queries-988653d.json)
после повреждения. В [24 парах](INDEX-MEASUREMENTS.md#повтор-в-редакторах-и-на-установленном-core)
пакетное чтение ускорилось ценой роста пика RSS.

На [`f8ea370` в Windows](evidence/workbench-f8ea370.json) прошли 5 429 тестов,
51 вложенная проверка учтена отдельно, пропущена 1 481. Для Zword под Node
[совпали результаты](evidence/editor-review-f8ea370.json) на Linux WASM
и на модуле из профиля Windows. [Product checks](https://github.com/DmitrL-dev/1cai-public/actions/runs/52719127385)
прошли семь задач из восьми. В сравнении с прежним алгоритмом BSL проверка
хеша отклонила файл из текущей версии после изменения строки документации.

На `a3a0226` [Companion через WASM под Node](evidence/zword-review-a3a0226.json)
вернул выделение к вызову BSL и отказал после отзыва доступа.
В [контрольных замерах](INDEX-MEASUREMENTS.md#один-сеанс-при-прямом-запросе)
сверили число сеансов, байты ответов, время и память на Linux и двух Mac.
Установочная поддержка macOS не заявлена.

В [Windows на `a3a0226`](evidence/workbench-a3a0226.json) прошли 5 419 тестов,
51 вложенная проверка учтена отдельно, пропущено 1 480. При [запуске Theia](INDEX-MEASUREMENTS.md#запуск-theia-с-открытой-вкладкой)
с видимым файлом готовность наступала раньше во всех шести парах.
При обычном запуске пять раз из шести пришлось ждать дольше.

В [двух установках Linux](evidence/installed-linux-a3a0226.json) на Python
3.11 и 3.12 прошли 5 785 и 5 784 теста при 1 115 и 1 116 пропусках.
В каждом случае отдельно учтены 53 вложенные проверки. В пересекающихся
адресных наборах по 269 успешных тестов и 8 пропусков. В [архиве](evidence/offline-linux-a3a0226.json)
сверены 210 файлов и установка с 30 дистрибутивами. [Индекс в CLI и SDK](evidence/installed-queries-a3a0226.json)
проверен с отдельной библиотекой разработки. В [24 парах](INDEX-MEASUREMENTS.md#четыре-чтения-и-один-пакет-на-установленном-core)
пакет ускорил чтение и увеличил пик памяти.

На [`a894df7`](https://github.com/DmitrL-dev/1cai-public/commit/a894df7cb07f6965a5e4e5f8eb74b096d847264e)
прошли шесть запущенных процессов CI. [Установленные редакторы](INDEX-MEASUREMENTS.md#возврат-к-правке-в-двух-редакторах)
сохранили выделение и правку, при перезапуске Theia выросло время готовности.
В [Windows](evidence/workbench-a894df7.json) прошли 5 411 тестов, отдельно
учтена 51 вложенная проверка, пропущено 1 456. В [Linux](evidence/installed-linux-a894df7.json)
для Python 3.11 и 3.12 прошли 5 759 и 5 758 тестов при 1 109 и 1 110
пропусках. В каждом пересекающемся адресном наборе прошли 245 тестов,
пропущены восемь. В обеих установках совпали wheel и модуль Rust. SHA-256
модуля `d5982503…` совпал с [опытом Zword](evidence/zword-review-a894df7.json).

Измерение чтения на 1 024 файлах на этом SHA не запускалось. На `17f0345`
[сверили три отчёта и пересборку](INDEX-MEASUREMENTS.md#одна-таблица-путей-снимка).
Оба контроля старого ABI дали ожидаемые отказы. У Linux снизился пик памяти
малого пакета, при чтении файла результат зависит от пути запуска. У Intel Mac
время чтения файла выросло в пяти парах из шести. В [Windows на том же SHA](evidence/workbench-17f0345.json)
прошли 5 411 тестов, отдельно учтена 51 вложенная проверка, пропущено 1 456.
В обеих оболочках сверили по шесть перечитываний и возврат к правке.
Длинную серию и парный запуск редакторов на этом SHA не повторяли.
Состав поставки не менялся.

На `17f0345` [две установки Linux](evidence/installed-linux-17f0345.json)
прошли 5 759 и 5 758 тестов соответственно. Пропущено 1 109 и 1 110,
ещё по 53 проверки выполнено отдельно. В [автономном комплекте](evidence/offline-linux-17f0345.json)
сверены 210 записей и 30 дистрибутивов. Разрешения на выпуск нет.

На `4aee3f9` [повторное открытие сравнения](evidence/zword-review-4aee3f9.json)
прошло шесть пар на собственных библиотеках. После отзыва доступа Core
вернул `PROJECT_FORBIDDEN`. Показ в редакторе и наблюдение в сеансе открыты.
В [Windows на той же версии](evidence/workbench-4aee3f9.json) прошли
5 411 тестов с 1 462 пропусками и 51 дополнительной проверкой. В каждой
оболочке сверены шесть перечитываний. Все семь заданий верхнего уровня
[на `4aee3f9`](https://github.com/DmitrL-dev/1cai-public/commit/4aee3f9c3c380e9b94138f4526f858fd9a6c27f6/checks)
завершились успешно.

В [установленных комплектах Linux на `4aee3f9`](evidence/installed-linux-4aee3f9.json)
прошли 5 759 и 5 758 тестов с 1 115 и 1 116 пропусками, дополнительно
по 53 проверки. В каждом пересекающемся профильном наборе прошёл 251 тест,
пропущены восемь. В [проверенном архиве](evidence/offline-linux-4aee3f9.json)
210 записей. В изолированной установке сверены все 30 дистрибутивов.

## Статус разработки 24 декабря 2026, UTC

На `04f98d1` [замер Linux](https://github.com/DmitrL-dev/1cai-public/actions/runs/51592920794/job/159462443285)
остановился при сверке старого ABI. Контроль для замеров уже поддерживает
сравнение. Для проверки отсутствия операции нужна [отдельная версия модуля](CONTINUATION.md#контрольная-точка-24-декабря).
Эффект объединения таблиц и поведение Theia на новом коде пока не подтверждены.

На [`4731a2b`](https://github.com/DmitrL-dev/1cai-public/commit/4731a2bb154bec13e4ea3aabce4bb49ba5434a0c)
[основной набор Windows](https://github.com/DmitrL-dev/1cai-public/actions/runs/51586651314/job/159441604951)
завершился с 5 411 успешными тестами, 51 вложенной проверкой и 1 449
пропусками. [Возврат к Git](evidence/git-return-4731a2b.json) и
[130 перечитываний в VSCodium](evidence/navigation-codium-4731a2b.json)
прошли. В Theia [не подтверждён показ исходника](INDEX-MEASUREMENTS.md#потеря-фокуса-при-первом-показе)
после перезапуска. Парный замер с `9f1d06e` не начался. CI этого SHA
не прошёл. Открыты повтор в обеих оболочках с раздельными счётчиками
памяти и [проверка несохранённой правки](WORKBENCH.md#возврат-в-несохранённый-текст).

Прошли [побайтовое сравнение сборок Linux](INDEX-MEASUREMENTS.md#два-одинаковых-модуля-linux),
[чтение на трёх системах](INDEX-MEASUREMENTS.md#чтение-после-пересборки-core)
и [18 запросов с результатами Zword](INDEX-MEASUREMENTS.md#сколько-стоит-пояснение-zword).
Для собственных библиотек Delivery сверены пояснения о неполных индексах,
отзыв доступа и отмена. Связь с реальным выполнением на платформе не проверялась.

В [двух установках Linux](evidence/installed-linux-4731a2b.json) совпали
wheel и нативный модуль. Хеш `c3fc1d89…` совпадает с результатами обеих
пересборок, проверки Zword и замера чтения. На Python 3.11 прошли
5 752 теста, пропущены 1 109. На Python 3.12 прошёл 5 751 тест, пропущены
1 110. В каждом пересекающемся адресном наборе прошли 238 проверок,
пропущены восемь. Из семи процессов CI прошли шесть.
Новые проверки [таблицы Rust](INDEX-MEASUREMENTS.md#одна-таблица-путей-снимка)
и установленного редактора требуют своих результатов на новом SHA.

На [`3eb15ac`](https://github.com/DmitrL-dev/1cai-public/commit/3eb15ac565c2900409596fa360f176a846f511e2)
завершились сборки Rust 1.92.0 и [повтор сравнения Zword](INDEX-MEASUREMENTS.md#возврат-результата-в-один-проект).
Проверка [двух каталогов Linux](INDEX-MEASUREMENTS.md#влияние-каталога-сборки-linux)
обнаружила расхождение на байте 41. Весь CI этого SHA не прошёл.

На [Windows](https://github.com/DmitrL-dev/1cai-public/actions/runs/51580605407/job/159421591508)
в этой ревизии прошли 5 411 тестов и 51 вложенная проверка, пропущены 1 445.
Сверены [возврат к Git с несохранённой правкой](evidence/git-return-3eb15ac.json)
и [две серии по 130 команд](evidence/navigation-focus-3eb15ac.json).
В Theia и VSCodium прошли все 12 измерений частной памяти процессов
с первой попытки. [Память после команд](INDEX-MEASUREMENTS.md#текущая-память-процессов-редактора)
к концу серии была ниже начального значения в обеих оболочках.
Замеры [чтения снимка на Linux и обоих Mac](INDEX-MEASUREMENTS.md#повтор-на-трёх-системах)
завершились отдельно от неудачной сверки сборок.

В [двух установках Linux](evidence/installed-linux-3eb15ac.json) совпали
wheel и модуль `7040042c…`. Для Python 3.11 прошли 5 752 теста, пропущены
1 105. Для Python 3.12 прошёл 5 751 тест, пропущены 1 106. В обоих адресных
наборах прошли 234 проверки, пропущены восемь. Наборы пересекаются.
Модуль измерения снимков и сравнения Zword `a4446088…` отличается от
установленного. Шесть процессов CI из семи завершились успешно.

В [проверке повторяемости на `48160eb`](https://github.com/DmitrL-dev/1cai-public/actions/runs/51580354122/job/159420634458)
Rust 1.92.0 остановил сборку с `E0658`. Причина в полуоткрытых диапазонах
внутри шаблона массива. В исправлении используются сравнения целых чисел.
Результатов пересборки на `48160eb` нет.

На [`9f1d06e`](https://github.com/DmitrL-dev/1cai-public/commit/9f1d06efc906c15ea23a81a3ad322a7d569695d4)
для одного проекта прошла [проверка возврата сравнения Zword](evidence/zword-review-9f1d06e.json)
из изолированного процесса. Совпали архивы, обе библиотеки и оба списка
отличий. Выдача при отмене и после отзыва доступа отклонена. Время
и память измерены [отдельно от запуска анализатора](INDEX-MEASUREMENTS.md#возврат-результата-в-один-проект).
Проверена связь с макетом. Факт вызова конкретной функции остаётся неизвестен.

В [Windows](https://github.com/DmitrL-dev/1cai-public/actions/runs/51574971507/job/159402596675)
прошли 5 411 тестов и 51 вложенная проверка, пропущены 1 444 теста.
Редактор восстанавливал контекст быстрее во [всех 12 парах](evidence/paired-reload-9f1d06e.json).
В [длинных сеансах](evidence/navigation-focus-9f1d06e.json)
прошли первое открытие после перезапуска, 260 перечитываний
без потери фокуса и переходы от вызова к подключению и обратно. В VSCodium
подтверждён [возврат к списку Git](evidence/git-return-9f1d06e.json)
с несохранённой правкой. Эти проверки не включают оценку доступности человеком.

На [Linux с Python 3.11 и 3.12](evidence/installed-linux-9f1d06e.json)
прошли 5 752 и 5 751 тест соответственно, пропущены 1 104 и 1 105.
В каждом адресном наборе прошли 234 проверки, включая пять проверок
возврата сравнения на синтетических случаях, пропущены восемь.
Наборы пересекаются. Установленные модули совпали между собой
(`cf7baa57…`). В опытах с Zword и снимком совпали модули `19aee01c…`.
Все семь процессов CI завершились успешно, включая [браузер](https://github.com/DmitrL-dev/1cai-public/actions/runs/51574971245).
После [отмены в очереди](https://github.com/DmitrL-dev/1cai-public/actions/runs/51574971352/job/159402595500)
прошёл [повтор на Mac с Intel](https://github.com/DmitrL-dev/1cai-public/actions/runs/51574971352/job/159410800236).

Сверены [измерения на Linux x64, macOS arm64 и x64](INDEX-MEASUREMENTS.md#два-снимка-в-одном-проекте).
Рост медианы пика RSS одиночного чтения на Linux составил 0,31–0,77%
на одинаковых путях запуска. У пакета на 8 261 байт пик снизился в шести
парах из шести. Предстоит [повторить сборку в разных каталогах](INDEX-MEASUREMENTS.md#влияние-каталога-сборки-linux).

На [`8b80152`](https://github.com/DmitrL-dev/1cai-public/commit/8b8015288ad246685d3255c616c3f07899d0c1ea)
в [Windows](https://github.com/DmitrL-dev/1cai-public/actions/runs/51567750043/job/159378536615)
прошли 5 411 тестов и 51 вложенная проверка, пропущено 1 438 тестов.
[Установленные редакторы](evidence/navigation-focus-8b80152.json) сохранили
выделение при 260 перечитываниях, VSCodium вернулся к [плану Git](evidence/git-return-8b80152.json)
с несохранённым текстом. В [сравнении двух VSIX](INDEX-MEASUREMENTS.md#перечитывание-без-предварительного-списка)
время команды снизилось в 12 парах из 12. В обеих оболочках медиана
RSS хоста после команд выросла. Прошли [браузерные проверки](https://github.com/DmitrL-dev/1cai-public/actions/runs/51567749879).

На Linux [два архива макетов](evidence/zword-archive-8b80152.json)
дали те же входы, что и [прямое сравнение с Zword](evidence/zword-owned-pair-8b80152.json).
Измерены [время и память Core](evidence/snapshot-frames-linux-8b80152.json).
Использованы только собственные примеры. Для подтверждения выбора
компоненты во время исполнения нужен стенд с платформой.

В [двух установках Linux на `8b80152`](evidence/installed-linux-8b80152.json)
совпали SHA-256 wheel и модуля Rust. На Python 3.11 прошли 5 752 теста,
пропущены 1 098. На Python 3.12 прошёл 5 751 тест, пропущены 1 099.
В адресном наборе каждой версии прошли 229 проверок, в том числе
17 для архивов, пропущены семь. Эти наборы пересекаются. Для модуля
в этих установках SHA-256 начинается с `d186be49`, в измерении снимка
и сравнении Zword с `3c97d8be`. Время и RSS относятся к измеренной сборке.

Для `8b80152` GitHub отменил [первое задание macOS arm64](https://github.com/DmitrL-dev/1cai-public/actions/runs/51567750009/job/159378535454)
и [повторное задание](https://github.com/DmitrL-dev/1cai-public/actions/runs/51567750009/job/159389993937)
до выделения машины. Замеров для этой архитектуры нет. В следующей серии
macOS x64 и arm64 получают отдельные задания и независимые отчёты.

На [`8aaa0e6`](https://github.com/DmitrL-dev/1cai-public/commit/8aaa0e69cb44ff5d56d0794fcd690f24b05e5e99)
в [Windows](https://github.com/DmitrL-dev/1cai-public/actions/runs/51561301441/job/159356936923)
прошли 5 411 тестов и 51 вложенная проверка, пропущено 1 420 тестов.
В [установленных Theia и VSCodium](evidence/navigation-focus-8aaa0e6.json)
сохранились фокус и выделение при [130 повторах в каждой оболочке](INDEX-MEASUREMENTS.md#длинный-сеанс-после-повторного-открытия).
В [VSCodium](evidence/git-return-8aaa0e6.json) подтверждён возврат к плану
Git с несохранённым текстом. Прошли [проверка браузера](https://github.com/DmitrL-dev/1cai-public/actions/runs/51561301415)
и [сравнение двух сборок с Zword](evidence/zword-owned-pair-8aaa0e6.json).
В [парном опыте](INDEX-MEASUREMENTS.md#время-запуска-в-парах) перечитывание
ускорилось во всех 12 парах. До готовности Theia в пяти парах из шести
потребовалось больше времени.

GitHub дважды не смог назначить исполнителя macOS arm64 [при первом запуске](https://github.com/DmitrL-dev/1cai-public/actions/runs/51561301542/job/159356936843)
и [при повторе](https://github.com/DmitrL-dev/1cai-public/actions/runs/51561301542/job/159366267828).
Оба задания остановились в очереди. Для `8aaa0e6` нет результатов на macOS.

В [двух установках Linux](evidence/installed-linux-8aaa0e6.json) совпали
SHA-256 пакета и модуля Rust. В диагностическом наборе для Python 3.11
и 3.12 прошли соответственно 5 752 и 5 751 тест, пропущены 1 080 и 1 081.
В обеих установках по 212 адресных проверок прошли и шесть пропущены.
Наборы пересекаются. Сверены четыре отказа в чтении, а на Python 3.11
также разделение личных профилей двух пользователей.

На Linux [проверили UUID общего макета](INDEX-MEASUREMENTS.md#вызов-bsl-и-объявление-макета).
На одинаковых путях запуска [пик RSS снизился в 12 парах из 12](INDEX-MEASUREMENTS.md#память-таблицы-атрибутов-снимка).
В следующей версии по отдельности проверяем чтение без запроса списка
и [содержимое макета](../../rust/platform-research/README.md#архив-одной-компоненты).
Оба изменения требуют результатов на новом SHA. Выбор фактической библиотеки
и исполнение вызова на платформе остаются открытыми.

На [`fc938b1`](https://github.com/DmitrL-dev/1cai-public/commit/fc938b1998aaf14111ddf60fd17619f2a490c082)
прошли семь проверок GitHub. В [установленных комплектах Linux](evidence/installed-linux-fc938b1.json)
для Python 3.11 и 3.12 совпали SHA-256 пакета и модуля Rust. В полном
диагностическом наборе прошли 5 749 и 5 748 тестов, пропущены 1 068 и 1 069.
Отдельно в каждой установке прошли 197 адресных проверок, пропущены шесть.
Наборы пересекаются. Проверка с двумя UID на Python 3.11 охватывает личные
профили, доступ к общему проекту пока открыт для проверки.

В [Windows](https://github.com/DmitrL-dev/1cai-public/actions/runs/51552860301/job/159328896156)
прошли 5 411 тестов и 51 вложенная проверка, пропущено 1 405 тестов.
В [установленных редакторах](https://github.com/DmitrL-dev/1cai-public/actions/runs/51552860301/job/159330286109)
команда возврата [восстановила выделение вызова BSL](WORKBENCH.md#переход-из-метода-к-подключению).
В каждом редакторе за шесть перечитываний модель и фокус не менялись.
В [установленном VSCodium](evidence/git-return-fc938b1.json) повторно
проверили возврат к плану Git при несохранённой правке.
Завершилась [проверка браузера в Linux](https://github.com/DmitrL-dev/1cai-public/actions/runs/51552860501).
В [12 дополнительных парах](INDEX-MEASUREMENTS.md#одинаковые-пути-запуска-core)
на Linux одинаковые пути запуска уменьшили разницу пиков RSS. Во всех
парах чтение ускорилось, пик всё ещё выше. В [18 парах с Zword](evidence/zword-owned-pair-fc938b1.json)
повторились результаты по обоим экспортам и обе причины неполноты.

На [`699f45b`](https://github.com/DmitrL-dev/1cai-public/commit/699f45b5b6ca7a0676ee53c3b2f347ab00cce42e)
завершились все шесть автоматических проверок. В [установках Linux](evidence/installed-linux-699f45b.json)
сверены хеши wheel и модуля Rust. На Python 3.11 и 3.12
в диагностических наборах прошли 5 749 и 5 748 тестов,
пропущены 1 068 и 1 069 соответственно. Под разными UID
повторно проверена изоляция двух личных профилей на Python 3.11.

На [`699f45b` в Windows](https://github.com/DmitrL-dev/1cai-public/actions/runs/51545618747/job/159304918388)
прошли 5 411 тестов и 51 вложенная проверка, пропущено 1 405 тестов.
В установленном VSCodium [возврат к строке Git](evidence/git-return-699f45b.json)
сохранил текст и обратное выделение. [Обе оболочки](evidence/navigation-focus-699f45b.json)
сохранили фокус и одну модель при шести перечитываниях. В [24 парных запусках](INDEX-MEASUREMENTS.md#парные-запуски-редакторов)
ускорилось перечитывание. В Theia уменьшился рост RSS хоста во всех парах,
время до готовности выросло в пяти из шести. В Linux прошли
[16 проверок каталогов](INDEX-MEASUREMENTS.md#чтение-acl-закрытых-каталогов)
с обеими ACL. При чтении одного файла на снимке из 1 024 входов
медиана времени снизилась на 24,01%, пик RSS вырос на 2,10%.

В [`e93ede0`](https://github.com/DmitrL-dev/1cai-public/commit/e93ede0b6f0ca1225e2c919ab310ce4b658ee3f2)
прошли шесть из семи проверок. В [основном наборе Windows](https://github.com/DmitrL-dev/1cai-public/actions/runs/51539878815/job/159285964023)
прошли 5 411 тестов, пропущено 1 396. В [установленных сборках Linux](evidence/installed-linux-e93ede0.json)
совпали пакеты и модуль Rust. В диагностических наборах Python 3.11 и 3.12
прошли 5 740 и 5 739 тестов, пропущены 1 068 и 1 069 соответственно.
Подтверждены [изоляция двух профилей с разными UID](PORTABLE-CORE.md#два-пользователя-linux)
и [разбор времени открытия](INDEX-MEASUREMENTS.md#из-чего-складывается-время-открытия)
на Linux и macOS. В [повторном сравнении Zword](evidence/zword-owned-pair-e93ede0.json)
подтверждены оба результата и обе причины неполноты.
На Windows [выделение и фокус](evidence/navigation-focus-e93ede0.json)
сохранились. В [отдельном сравнении VSIX](INDEX-MEASUREMENTS.md#парные-запуски-редакторов)
обнаружена ошибка подготовки служебного расширения Theia.
Эта серия не дала парных оценок времени и памяти.

На [Windows, `863a3fe`](https://github.com/DmitrL-dev/1cai-public/actions/runs/51533803116)
в двух редакторах сверены [выделение и фокус](evidence/navigation-focus-863a3fe.json).
Пик группы при перезапуске Theia достиг 1 357,92 МиБ. В последующей
[парной проверке](INDEX-MEASUREMENTS.md#парные-запуски-редакторов) пик группы
снизился в трёх парах из шести.
На [Linux](INDEX-MEASUREMENTS.md#где-проходит-время-пакетного-чтения)
пиковый RSS двух размеров пакета уменьшился на 1,90% и 2,23%.
Пик одиночного чтения и время передачи пакета на границе 1 МиБ выросли.
После двух отмен до старта GitHub выделил исполнителя arm64, и
[измерения macOS](evidence/snapshot-frames-macos-863a3fe.json) завершились.
В [18 парах с Zword](evidence/zword-owned-pair-863a3fe.json) совпали
результаты обеих версий адаптера. Неполнота индексов сохранилась.

Для [`863a3fe`](https://github.com/DmitrL-dev/1cai-public/commit/863a3fedf675e08c5a93640d4f4e9499f9be79b4)
прошли все семь автоматических проверок. В [основном наборе Windows](https://github.com/DmitrL-dev/1cai-public/actions/runs/51533803116)
прошли 5 411 тестов, пропущено 1 396. В [диагностическом наборе Linux](https://github.com/DmitrL-dev/1cai-public/actions/runs/51533803055)
с Python 3.11 прошли 5 740, пропущено 1 068, с Python 3.12 прошли 5 739,
пропущено 1 069. В [отдельных проверках Core](evidence/installed-linux-863a3fe.json)
обе версии дали 188 успешных проверок и шесть пропусков. Сверены байты
установленного пакета и модуля Rust, две выдачи доступа и четыре отказа под одним UID.
Наборы пересекаются, складывать числа нельзя.

В `8282445` на Linux [снижен пиковый RSS](INDEX-MEASUREMENTS.md#память-при-чтении-одного-файла)
при чтении и создании черновика. На Windows [оба редактора удержали фокус](WORKBENCH.md#фокус-при-возврате-к-черновику)
при работе в двух окнах. На `eaf1e81` в Linux [пик пакетного чтения](INDEX-MEASUREMENTS.md#пакетное-чтение-выбранных-файлов)
снизился на 13,45%. В Windows [подтверждено накопление документов](INDEX-MEASUREMENTS.md#шесть-перечитываний-одного-исходника)
в обеих оболочках. В [установленных сборках на `6ab2976`](evidence/navigation-focus-6ab2976.json)
после исправления сохранилась одна модель, смен фокуса не было. Пик
группы процессов при перезапуске Theia вырос с 1 325,00 до 1 333,65 МиБ.

В [отдельном запуске #84](SOURCE-FACTS-REVIEW.md#что-показал-запуск-24-декабря)
установка прошла. Два из 176 случаев завершились ошибкой. Перенос отложен.

**В разработке.** [Исследование платформы и интеграция Zword](PLATFORM-RESEARCH.md)
добавлены во [все восемь этапов](../../ROADMAP.md#zword-и-исследование-платформы).
Для [двух библиотек Rust](../../rust/platform-research/README.md#первый-опыт-на-linux-x64)
на `359aee8` шесть раз совпали результаты сравнения и эталон.
На [`19f26c2`](../../rust/platform-research/README.md#повторная-проверка-с-кодами-причин)
прошли 11 целевых тестов и повторное сравнение. Индекс функций
каждой библиотеки неполон. На `8282445` [18 пар запусков](../../rust/platform-research/README.md#выбор-из-трёх-записей-и-контроль-на-одной)
подтвердили совпадение библиотек при выборе из трёх записей.
На `6ab2976` в двух установленных оболочках [проверен переход по BSL](WORKBENCH.md#переход-из-метода-к-подключению).
[Сравнение с Zword](evidence/zword-owned-pair-6ab2976.json) выполнялось отдельно.
Запуск анализатора из IDE, проверка модулей платформы и прогноз последствий
обновлений остаются открыты.
Состав опубликованной пары и перечень поддержанных операций не менялись.
На [`800abe0`](https://github.com/DmitrL-dev/1cai-public/commit/800abe052e795f4f5e2a4523e640a9d49f816ccf)
прошли [Windows](https://github.com/DmitrL-dev/1cai-public/actions/runs/51451244115),
[Linux](https://github.com/DmitrL-dev/1cai-public/actions/runs/51451244141),
[GUI](https://github.com/DmitrL-dev/1cai-public/actions/runs/51451244091),
[диагностическое ядро](https://github.com/DmitrL-dev/1cai-public/actions/runs/51451244108)
и [сайт](https://github.com/DmitrL-dev/1cai-public/actions/runs/51451244116).

**Проверки исходников.** На [`1cb9b64`](https://github.com/DmitrL-dev/1cai-public/commit/1cb9b64dcb0196e09afd257acda58222d84b4070)
успешно завершились [проверки продукта](https://github.com/DmitrL-dev/1cai-public/actions/runs/51303545245),
[переносимости](https://github.com/DmitrL-dev/1cai-public/actions/runs/51303545150),
[GUI](https://github.com/DmitrL-dev/1cai-public/actions/runs/51303545163),
[диагностического ядра](https://github.com/DmitrL-dev/1cai-public/actions/runs/51303545178)
и [сайта](https://github.com/DmitrL-dev/1cai-public/actions/runs/51303545762).
Эти запуски относятся к исходникам до изменения плана. Приёмка интеграции
с Zword, стенда и финальной поставки остаётся открытой.

Для [повторных проверок снимка](INDEX-MEASUREMENTS.md#повторные-проверки-снимка-и-черновики) прошли
18 проверок каталога, 148 тестов CLI, MCP и чтения с 22 подпроверками,
а также 14 тестов Rust для утилит проверки поставки. Три проверки требуют
Linux. На 512 файлах совпали ответы и образ индекса.
[На 1 024 файлах](INDEX-MEASUREMENTS.md#отдельная-проверка-на-1-024-файлах)
время чтения и создания черновика снизилось, медиана пикового RSS
в Linux выросла. [CI по ветке main](https://github.com/DmitrL-dev/1cai-public/actions?query=branch%3Amain)
и квалификацию установленных пакетов сверять по SHA каждой отправки.

На `800abe0` проверены [установленные профили Linux](INDEX-MEASUREMENTS.md#установленные-профили-linux)
в двух версиях Python. Совпали сохранённые байты и повтор операции.
После отзыва доступа чтение закрыто. Проверки разных пользователей ОС
и полная квалификация поставки остаются открыты.

На [`46cc9da`](https://github.com/DmitrL-dev/1cai-public/actions/runs/51460706016)
прошли семь заданий Windows. В [проверке Python](https://github.com/DmitrL-dev/1cai-public/actions/runs/51460706016/job/159025042190)
прошли 5 411 тестов и 51 подпроверка, пропущены 1 390 тестов.
Эта версия предшествует изменениям разбора конструктора BSL.

В сборке разработки [сравнение между слоями](THREE-WAY-UPDATES.md#перенос-между-слоями)
проверяет выбранные назначения по обеим веткам. Локально сверены
[время и память CLI](INDEX-MEASUREMENTS.md#проверка-переноса-между-слоями).
В [установленном комплекте Windows](INDEX-MEASUREMENTS.md#перенос-между-слоями-в-установленном-редакторе)
сверены 19 путей, 18 входов и 21 идентификатор.
Приёмка выбора с клавиатуры открыта.

На [`3e1f918`](INDEX-MEASUREMENTS.md#проверки-main-на-3e1f918) прошли все пять
процессов CI. Установленные CLI и Companion сверили [переименование](THREE-WAY-UPDATES.md#поиск-перенесённого-модуля-по-uuid)
и [связи XML и MDO с кодом](THREE-WAY-UPDATES.md#модули-изменённого-описания).
В отчётах совпали 20 идентификаторов. [Замеры по описаниям](INDEX-MEASUREMENTS.md#модули-по-изменённому-описанию)
выполнены локально на macOS. Публичная поддержка macOS и нативная
проверка на платформе остаются открытыми.

Для [`unlinked`](INDEX-MEASUREMENTS.md#события-без-привязки) подтверждены
отбор, координаты, отдельное чтение исходника и отказ при подмене.
Локально выполнено 167 тестов Rust и 248 проверок CLI, MCP и редактора.
Пять дополнительных режимов замеров пропущены в этой выборке.
На [`703e2fe`](INDEX-MEASUREMENTS.md#проверки-main-на-703e2fe)
установленный Companion открыл строку XML и комментарий BSL.
Результат подтверждён после перезапуска и смены снимка. CLI и MCP совпали.

В новой сборке разработки [выбор модуля из списка Git](THREE-WAY-UPDATES.md#объект-по-пути-модуля)
сверен локально в Rust, CLI и WebAssembly. Прошли 169 тестов Rust и
212 проверок со стороны Core и редактора. Пропущены отдельный тест
производительности прежнего режима и проверка ACL Linux. Для новой
проверки опубликованы [108 измерений](INDEX-MEASUREMENTS.md#сверка-объекта-модуля).
В [установленной сборке на `1387d00`](INDEX-MEASUREMENTS.md#проверки-main-на-1387d00)
совпали все 15 идентификаторов. Открыта ручная проверка по шагам.

Для [сверки с BSL Language Server](INDEX-MEASUREMENTS.md#сверка-с-bsl-language-server)
проверили 14 модулей, 512 объявлений, 723 локальных вызова и отмену
тестовой правки. Из 57 строковых обработчиков на 20 сервер не показал
переходов и обратных ссылок. Исполнение на платформе остаётся открытым.

В исходниках для [сравнения трёх версий](WORKBENCH.md#проверка-правки-по-истории-git)
проверены локальные коммиты SHA-1 и SHA-256, привязка к сохранению,
выбор при конфликте и отказ при подмене. Доступны
[54 замера времени и памяти](INDEX-MEASUREMENTS.md#три-коммита-и-черновик).
На [`c856c9e`](INDEX-MEASUREMENTS.md#проверки-main-на-c856c9e)
совпали все 11 идентификаторов установленного редактора и CLI в Windows.
Для [плана по нескольким файлам](THREE-WAY-UPDATES.md#проверка-трёх-снимков-git)
сверили [13 идентификаторов в установленном комплекте Windows](INDEX-MEASUREMENTS.md#проверки-main-на-b7954af)
и [время проверки трёх снимков на POSIX](INDEX-MEASUREMENTS.md#проверка-каталогов-в-rust).
План работает только для просмотра. [Измерения Linux](INDEX-MEASUREMENTS.md#проверка-комплекта-linux)
разделяют черновик и отдельный третий снимок. Для обоих установленных
комплектов [сверены манифесты и измерения](INDEX-MEASUREMENTS.md#проверки-main-на-d8e96e5).
Для полного плана нужны ручной выбор и лицензированный стенд.

В [основную ветку](https://github.com/DmitrL-dev/1cai-public/commit/66924c2c51c7e077771859030c7f612b42405ee3)
вошли постоянный индекс Rust для CLI, MCP и Companion, пакетное чтение
и сверка сохранённого черновика. [Установленные VSCodium и Theia](INDEX-MEASUREMENTS.md#проверка-возврата-в-редактор)
после перезапуска открыли выбранный модуль и повторно проверили текст.
Предыдущий сбой с другой активной вкладкой воспроизвели в локальном
тесте. На исправленной сборке сценарий прошёл в обоих редакторах.
Устойчивость на разных машинах и выбор оболочки остаются открыты.

В [отчёте о проверке](PROPOSAL-PLATFORM-CHECK.md#привязка-к-операции-сохранения)
различаем операции сохранения одинакового текста. Для [точек останова](BREAKPOINTS.md)
сверили ответы на тестовой записи, в том числе запоздалый ответ.
Выпущенные версии пакетов не менялись. Исполнение на платформе,
отладку и подтверждение применения предстоит проверить на стенде.

## История проверок исходников main

PR #101 объединён в main одним squash-коммитом
`413cc65c177a46a1087c641148c7df3f9a616934`, дерево
`4da121995d8936b09ad9fbbc17f7f800571eef99`.
[Повторные CI main](evidence/development-ci-413cc65-20261016.json) подтвердили:

- Windows: **4274 passed / 754 skipped + 51 passed subtests**, Node **585 passed**,
  Go и установленные проверки; 95 preflight controls считаются отдельно.
- Настоящий установленный Windows editor API workbench: обе фазы complete,
  разные Extension Host PID, cleanup завершён, inventory 54 файлов и runtime/license
  bindings проверены. Сохранение, conflict/revocation, Problems точной revision,
  restart и recovery durable intent выполнены без модели и работающего клиента платформы.
- Linux Python 3.11/3.12: по **4061 passed / 968 skipped**, failures/errors 0;
  известный Windows-oriented baseline не расширен. Полный собранный unit suite
  прошёл с указанными OS/runtime skips; это не приёмка всего Linux-продукта.
  Все 137 product files каждого wheel совпали с checkout: 127 Core/graph и
  10 diagnostics. Это число файлов отдельно от 127 требований реестра.
- Linux GUI: **43 browser / 963 backend / 98 frontend**, без failures/errors/skips,
  настоящий sandboxed browser, installed wheel и масштаб 200%.
- Diagnostic pilot: **38 framework controls / 42 synthetic episodes**;
  source hashes и evaluation перепроверены. Actual model runs — 0.

Автоматическая приёмка редактора не закрывает human GUI/accessibility, проверку на платформе,
все 24 IDE-сценария или качество AI. Эти CI не являются новым выпуском.
Исторические [Product failure `3cc29c2`](evidence/development-ci-3cc29c2-20261015.json)
и [inventory failure `553e1fa`](evidence/development-ci-553e1fa-20261015.json)
сохранены с прежними причинами и scope; успешный новый запуск их не переписывает.

[PR #102, HEAD `366db694c8ca46f8a643860fa819cfc65597d8da`](evidence/development-ci-366db69-20261016.json)
имеет 13 успешных выполненных checks; PR-only Pages deploy штатно пропущен.
Linux Python 3.11/3.12: по **4441 passed / 975 skipped**, без failures/errors;
44 actual Linux cases, включая 2 source SDK MCP cases прошли в каждой lane.
Installed CLI из проверенного wheel выполнил по 45 свежих вызовов: 42 success,
3 ожидаемых отказа, два capture, source/graph/history и receipt replay.
Windows regression: **4376 passed / 1039 skipped + 51 passed subtests**, Node 585;
editor first/restart и GUI 43/963/98 также проверены в scope квитанции.

PR слит squash в main `2e2dd4f1b34057fa58d9810f24781ce706a47f19`;
его дерево `32454b3da4a1fb6cbfc373a2b0c225bbb657bcd1` совпадает с проверенным.
Это PR source qualification: собственные fresh main push runs — отдельная проверка,
не результат этой записи. [Capture scope](PORTABLE-CORE.md#linux-capture-и-чтение-снимков):
GNU/Linux amd64, новый private project/default base layer и source/graph;
metadata/drafts/diff/native/live/macOS закрыты. Default limits — 64 МиБ total,
16 МиБ file, 4096 entries; это не полный B07 или максимумы внутренних adapters.
Source SDK tests и installed CLI не подтверждают будущий offline installed SDK.
Опубликованная пара и full-product readiness не изменились.

[Первый CI HEAD `5f7522b`](evidence/development-ci-5f7522b-20261016.json) завершился
с ошибками: exporter отказал до SDK-фазы, которая осталась NOT_RUN; нового
owned-kit artifact нет. Эта запись остаётся отрицательной. Исторический main
`2e2dd4f` также имел Product failure; его idle-stop root cause не установлен
успехом последующих запусков.

[PR #103, HEAD `c9cb31e`](evidence/development-ci-c9cb31e-20261016.json) принят
в ограниченном development scope: 13 выполненных checks SUCCESS, ожидаемый
PR-only Pages deploy SKIP. Squash main `8e7346ec973ace409d941e3d3091d1b8f84c6b99`
имеет то же дерево `7a3bdee313084810119633160a1674ee523e2c32`; его
[собственные fresh push CI](evidence/development-ci-8e7346e-20261016.json)
независимо завершили **14/14 checks SUCCESS**:

- Windows: **4472 passed / 1108 skipped + 51 passed subtests**, Node **585 passed**,
  Go — два tested packages passed, два packages без tests; 95 preflight отдельно.
- Linux: Python 3.11 — **4605 passed / 976 skipped**, Python 3.12 —
  **4604 passed / 977 skipped**, без failures/errors. По 46 actual Linux cases,
  включая два source SDK cases; installed CLI — по 45 свежих вызовов/10 outcomes.
- Настоящий Windows editor API: обе фазы complete, разные host PID, cleanup,
  inventory 54 и все 152 установленных product bytes/source bindings проверены.
- GUI: **43 browser / 963 backend / 98 frontend**, без failures/errors/skips,
  sandbox и масштаб 200%; diagnostic framework — 38 controls / 42 synthetic episodes,
  actual model runs 0. Девять файлов Pages сверены с source и публичным HTTP.

[Linux offline CLI/MCP kit](../../scripts/release/OWNED-LINUX-KIT.md) отдельно прошёл
синтетический actual installed scenario с offline hash-locked install / `pip check`,
официальным SDK stdio, capture/source/graph/history/replay и controlled pre-CAS
cancellation/cleanup. Original API hash/size проверены до guarded extraction;
четыре файла комплекта, 152 product files и 29 SDK wheels связаны с source.
Inventory — 30 distributions / 1082 RECORD payload files и четыре native imports;
это bound CI observation, не полная публичная копия installed venv.
Observed runtime: CPython 3.11.15 / GNU/Linux x86_64 / glibc 2.39 / kernel 6.17.
Minimum platform, OS-wide airgap, performance и Python 3.12 offline SDK не приняты.
Manifest остаётся `accepted:false` / `published:false` / `candidate:true`:
отдельный положительный scope receipt не является release authority.

Следующий source-контракт — [SNAP-DIFF-01](SNAPSHOT-DIFF.md): Linux paired CLI/MCP,
ранний общий POSIX budget и `rentgen_snapshot_diff` с конечным wire guard.
Windows CLI остаётся legacy; новый MCP имеет общий deadline/output guard
с прежними per-session resources, public macOS закрыт. Новый diff отсутствует
в `c9` / `8e`; local tests не заменяют его actual Linux/installed SDK-приёмку
для следующего точного source и финальных bytes.
[Первый CI `597e50e`](evidence/development-ci-597e50e-20261016.json)
остался отрицательным: Linux остановился на неверном tool-prefix oracle до capture,
Windows — в installed MCP workflow с недоступной внутренней ошибкой. Исправление
проверяющих клиентов требует нового точного CI; прежний отказ не переписывается.
[Exact-source CI `c2b6cd2`](evidence/development-ci-c2b6cd2-20261016.json) (PR #104,
squash main `2d8254a` с тем же tree) принял это исправление: Linux 3.11/3.12
4836/4835 passed без failures, installed CLI 45 вызовов, официальный SDK pair на трёх
capture, Windows 4652 passed / 1160 skipped без failures. Original artifacts сверены
по API size/SHA256 до разбора и независимо перепроверены.

Следующий source-блок — [TEST-RUN-QUAL-01](TEST-RUN-QUALIFICATION.md): `test-run-qualify`
и команда Companion повторно сверяют retained JUnit/exit/settings/журналы/inventory/
roundtrip с отчётом без запуска платформы. Досье `local_unattested`; native-приёмка открыта.
Опубликованные dev19 / Companion 0.1.20, 127 требований и 24 IDE-сценария
сохраняют прежний статус; full-product/native/model/human acceptance не объявлена.

[Локальный аудит плана выпуска](../../scripts/release/RELEASE-PLAN-CONTRACT.md)
проверяет source/tree, bytes и typed claims; полные criterion/topology adapters
ещё отсутствуют, поэтому это не qualification receipt и не разрешение stable.
Лицензированный стенд с платформой и EDT пока недоступен;
реализация и обычный CI продолжаются, native-приёмка остаётся открытой.

## Текущая опубликованная пара — Core dev19 / Companion 0.1.20

Опубликованы [Core dev19](https://github.com/DmitrL-dev/1cai-public/releases/tag/core-v0.1.0-dev19)
и [Companion 0.1.20](https://github.com/DmitrL-dev/1cai-public/releases/tag/companion-v0.1.20)
как prerelease. Основной комплект — Windows x64 / CPython 3.11.
Экспериментальное дополнение GNU/Linux x86_64 включает state/history,
ограниченный Rust ZIP import и локальный read-only GUI: поиск объектов,
полей и модулей, вхождения, сравнение двух ZIP, отчёт, инвентарь трёх ZIP
и ограниченный построчный diff. Снимки, черновики, merge/apply и диагностика
живой базы этим GUI не выполняются.

Core source commit: [`5eee97ea050c9f4c06eaceb4d191f16868fb0141`](https://github.com/DmitrL-dev/1cai-public/tree/5eee97ea050c9f4c06eaceb4d191f16868fb0141);
дерево `0e1bcfc82561e01091ad4c2a9274738739a982e8`. Exact-source CI, Windows offline installation/Companion→CLI
и Linux installed HTTP/Rust/browser сохранены в
[Core qualification](../../releases/core/0.1.0.dev19/qualification.json).
Анонимная загрузка, теги и размеры/SHA-256 финальных публичных файлов сохранены в
[квитанции публикации](evidence/release-dev19-publication-20261015.json).
Состав и точные accepted records: [Core notes](../../releases/core/0.1.0.dev19/RELEASE_NOTES.md),
[Core qualification](../../releases/core/0.1.0.dev19/qualification.json),
[Companion notes](../../releases/companion/0.1.20/RELEASE_NOTES.md).

`qualification.json` — неизменный снимок приёмки до Companion tag workflow
и публикации. Его `companion_tag_workflow_verified=false` и
`release_publication_verified=false` сохраняют фактическое состояние того этапа;
они не переписываются задним числом. Последующий
[tag workflow 38706909525](https://github.com/DmitrL-dev/1cai-public/actions/runs/38706909525)
успешен; [отдельная квитанция тега](evidence/companion-0.1.20-tag-20261015.json)
фиксирует проверку принятых VSIX/метаданных на release-record commit
`d5c4022dfaf413581614875c87df7ab679d87102`. Публичные файлы подтверждены
отдельной квитанцией публикации выше. Core tag остаётся на source
`5eee97ea050c9f4c06eaceb4d191f16868fb0141`; последующий main с документацией
не подменяет принятые bytes и SHA этих тегов.

Успешная Linux baseline-проверка не означает полностью зелёный Linux suite
или поддержку всего продукта на этой ОС. Для опубликованного dev19 новая
активация настоящего редактора не квалифицирована: более поздний main CI выше
относится к своим development bytes. Windows/macOS GUI, native platform business
workflow, качество AI и cold OwnerIPC остаются открытыми. Полная IDE остаётся планом.
Номера dev18 / 0.1.19 сохраняются у отдельного draft #84; его source-facts,
полный176/whole-process gate и независимая квалификация не входят в выпуск.

Встроенные README и инструкции из source commit сохраняют формулировки
момента сборки. Для установки dev19 используйте его release notes и
`INSTALL.md` финального Linux-архива; факт публикации подтверждает квитанция.
Предыдущие теги, assets и исторические evidence не перезаписаны.
[Текущий полный план](FULL-FINAL-PLAN.md) ведёт незакрытые задачи;
[датированная сверка dev19](RELEASE-PLAN-20261015.md) сохраняет историю выпуска.

## Исторический статус на 5 октября 2026

На 5 октября 2026 последняя подтверждённая пара — **Core dev17 / Companion 0.1.18**,
prerelease от 5 октября 2026. Основной комплект: Windows x64 / CPython 3.11.
Отдельно опубликовано экспериментальное дополнение Linux x86_64 для локального
состояния/истории, планировщиков и ограниченного Rust ZIP import. Полный продукт
на Linux/macOS и новая приёмка на платформе, в редакторе и с ИИ не заявлены.

Все десять публичных файлов двух выпусков скачаны без авторизации и сверены
по размеру и SHA256. Точные теги, хэши и успешный Companion tag workflow
сохранены в [квитанции публикации](evidence/release-dev17-publication-20261005.json).
Прежние релизы и принятые байты не изменены.

Более поздний checkout не тождествен принятой поставке. В частности,
[синтетический Rust diagnostic kernel](DIAGNOSTIC-KERNEL.md) остаётся отдельным
source-экспериментом и не входит в опубликованные пакеты. Пользовательская
узкая диагностика и native adapters остаются следующими этапами.

Переносимость принимается по операциям. Linux ZIP import не создаёт снимок,
граф или диагностику корректности; capture, live apply, проверку на платформе и Companion
этим дополнением не приняты. Полная Rust-перепись и универсальное ускорение
не заявлены. [Поддержка платформ](PLATFORM-SUPPORT.md) ·
[Актуальная дорожная карта](../../ROADMAP.md).

Экспериментальный Editor/Main witness имеет собственные синтетические проверки.
Он не подтверждает ежедневный AI-сценарий, качество произвольной модели или
работу на клиентских базах. Записи ниже сохраняют даты, версии и фактическую
область прежних проверок; их test counts не переносятся на новые сборки.

## История опубликованных проверок

Актуальная [карта рынка и выбранное направление](COMPETITOR-MATRIX.md)
поясняют, какие соседние инструменты мы интегрируем и какие незакрытые
сценарии остаются нашим преимуществом.

[Матрица совместимости и evidence](CONFIGURATION-COMPATIBILITY.md) отделяет
синтетический EDT read-only contract от исторических native экспериментов;
добавление corpus не квалифицирует типовые `.cf/.cfe` и live apply.

## Выпуск 5 октября 2026 — Core dev17 и Companion 0.1.18

Опубликованы [Core dev17](https://github.com/DmitrL-dev/1cai-public/releases/tag/core-v0.1.0-dev17)
и [Companion 0.1.18](https://github.com/DmitrL-dev/1cai-public/releases/tag/companion-v0.1.18)
как prerelease. Core tag указывает на принятый source commit
`25743f7066a139e0f197746c70b713953966294d`; Companion tag — на release-record commit
`a4d850414dcc3f6f8561e0fdccf3fb4def5fc63a`. Более поздние изменения документации
или исходников не пересобирают и не заменяют эти пакеты.

- Windows ZIP: **20 599 972 байта**, SHA256
  `c933fe4c33abe53033b765913b752aacb7fe897219641446d1709b125cc6f254`.
- Companion VSIX: **274 730 байт**, SHA256
  `7e3c6ade123390ad608fd3173061c4f040d46fd446eabaef6a29d9bfcf0dcd8e`.
- Экспериментальный Linux tar.gz: **888 538 байт**, SHA256
  `2b04459fed956bf7bc75f552ef47377508f79089c3b1575320ef6764c2eacf0f`.

Core release содержит четыре общих/Windows файла и три файла Linux-дополнения;
Companion — VSIX, `release.json` и `SHA256SUMS`. Все десять публичных downloads
проверены. [Companion tag workflow 37383702264](https://github.com/DmitrL-dev/1cai-public/actions/runs/37383702264)
завершился успешно; идентификаторы, размеры и хэши assets после него не изменились.
Нормализация переводов строк в теле Companion Release не меняла файлы.

[Квалификация точной поставки](../../releases/core/0.1.0.dev17/qualification.json)
сохраняет принятые Windows/Linux CI и installed-package проверки. Для Windows:
3253 Python-теста passed, 68 Linux-only skipped, 343 Node passed, Go и отдельные
native SCM/Git сценарии; офлайн-установка и 33 инструмента официального MCP SDK.
Linux имеет успешные целевые portable-проверки и свежую установку, но полный
диагностический suite не зелёный: в каждой lane сохранены 90 failures и 2 errors
без новых failure IDs относительно baseline. Это не приёмка полного Linux-продукта.
Поле `release_publication_verified=false` в неизменённой квалификации фиксирует
допубликационный этап; факт публикации добавляет отдельная
[квитанция](evidence/release-dev17-publication-20261005.json).

Новая установка/активация в настоящем редакторе, бизнес-сценарий на платформе,
реальное задание модели и cold OwnerIPC этой парой не квалифицированы.
Исторические native результаты остаются привязаны к своим версиям.

[Первый запуск](../../GETTING_STARTED.md) ·
[Core notes](../../releases/core/0.1.0.dev17/RELEASE_NOTES.md) ·
[Companion notes](../../releases/companion/0.1.18/RELEASE_NOTES.md).
README внутри неизменённых пакетов сохраняет development-формулировки момента
сборки; актуальный статус публикации задают release notes и эта квитанция.

## Выпуск 28 сентября 2026 — Core dev15 и Companion 0.1.15

Опубликованы [Core dev15](https://github.com/DmitrL-dev/1cai-public/releases/tag/core-v0.1.0-dev15) и
[Companion 0.1.15](https://github.com/DmitrL-dev/1cai-public/releases/tag/companion-v0.1.15) как prerelease.
[PR #39](https://github.com/DmitrL-dev/1cai-public/pull/39) объединён в main
`d489f50ebf9b5874790e40a8b36a005af17ce9d3`. Исходные CI 36346205723 / 36346211891,
финальные CI 36349309624 / 36349311952 и
[CI main 36351601703](https://github.com/DmitrL-dev/1cai-public/actions/runs/36351601703) приняты.
В каждом — **2488 Python / 69 Node**, Go, **24 этапа Windows**, отдельное
задание native-scm и отсутствие ошибок/пропусков. Все 521 локальных случая,
включая 38 live apply/recovery, найдены в каждом полном JUnit.
[Квитанция исходных CI](evidence/release-dev15-ci-20260928.json) сохраняет свой
этап; [квитанция публикации](evidence/release-dev15-publication-20260928.json)
добавляет final/main CI, теги, release workflow и семь публичных файлов.

Исправленные Core/MCP-команды читают project.version выбранных исходников,
разрешают точный wheel через LiteralPath и отказывают до установки при его
отсутствии. Старые версии из dist не подставляются. MCP использует отдельный
закреплённый hash lock; зависимости не обновлялись. Companion и генераторы
профилей явно принимают dev15, сохраняя прежние версии и проверки совпадения
профиля с фактической установкой. Исторические доказательства не переименованы.

Принятый push ZIP: **20463588 байт**, SHA-256
`30040b536163a8b92f7aa611392c1bed29701819b1fd9ceb024248bf4482f867`.
Отдельная офлайн-установка проверила внешний хеш, 40 файлов, 30 wheels,
32 MCP-инструмента и совпадение всех 103 рабочих файлов. Четыре сценария
Markdown-команд, snapshot pagination и observer выполнены заново на финальном
локальном source; wheel/sdist/scanner/зависимости совпали с CI.

[Нативный опыт и привязка поставки](DEV15-RELEASE-QUALIFICATION-20260928.md)
сохраняют source 242ed98 фактического запуска dev15: 23 шага, выбранная
ревизия 1 при latest 2, baseline failure/candidate pass и восстановление
завершённого результата новым процессом. 909 файлов запуска и шесть
исходников сохранены. Совпадение CI wheel/VSIX и установленных файлов
связывает доказательства; нового запуска редактора и платформы после слияния
SCM main не заявляется. Типовые конфигурации и editor live apply не приняты.

Каждое native-scm задание подтвердило пять настоящих запусков LocalService,
capture/STOP/interruption/recovery, ожидаемый отказ неверного проекта,
удаление службы и восстановление ACL/владельцев/привилегий. Это Source Observer
schema 1; Git/BSL schema 3 и непрерывная Git-служба требуют отдельной приёмки.

Подробные notes: [Core](../../releases/core/0.1.0.dev15/RELEASE_NOTES.md) и
[Companion](../../releases/companion/0.1.15/RELEASE_NOTES.md).
Core сохраняет принятый ZIP source `a792e63`, push CI 36346205723.
Companion собран из main `d489f50`; [release workflow 36354341023](https://github.com/DmitrL-dev/1cai-public/actions/runs/36354341023)
прошёл 69 Node-тестов и все 20 шагов. Четыре файла артефакта совпали
с подготовленной main-сборкой. VSIX: **209862 байта**, SHA-256
`57a3f8f9b3193e2d6284df542010384ac13000695becbe1dfff887f6c5a872fa`.
**Все семь публичных файлов скачаны без авторизации и сверены побайтно.**
[Подробный итоговый анонс](https://github.com/DmitrL-dev/1cai-public/pull/39#issuecomment-5860339115). Прежние теги/assets сохранены.
Полная self-hosted готовность не заявляется. Работу и ревью выполнил основной агент без субагентов;
независимого peer review нет. Production deployment не выполнялся.

## Выпуск 27 сентября 2026 — Core dev14 и Companion 0.1.14

Опубликованы [Core dev14](https://github.com/DmitrL-dev/1cai-public/releases/tag/core-v0.1.0-dev14) и
[Companion 0.1.14](https://github.com/DmitrL-dev/1cai-public/releases/tag/companion-v0.1.14) как prerelease.
[PR #34](https://github.com/DmitrL-dev/1cai-public/pull/34) объединён в main
`319871ced7c224c54af5b4cd1a622935646a2544`.
Исходный commit `3d36b5ac83ce36e3418378a104d7ba52ede0f9d1` принят после
[push CI 36306417536](https://github.com/DmitrL-dev/1cai-public/actions/runs/36306417536)
и [PR CI 36306421451](https://github.com/DmitrL-dev/1cai-public/actions/runs/36306421451).
Финальные CI [36309242973](https://github.com/DmitrL-dev/1cai-public/actions/runs/36309242973) /
[36309245906](https://github.com/DmitrL-dev/1cai-public/actions/runs/36309245906) и
[CI main 36311493158](https://github.com/DmitrL-dev/1cai-public/actions/runs/36311493158)
также приняты. В каждом из пяти запусков — **2443 Python-теста**,
**67 Node-тестов**, Go и **24 успешных шага**, без ошибок и пропусков.
Все 440 локальных случаев, включая 38 случаев двух live-apply suites,
присутствуют в каждом JUnit; эти количества входят в 2443.
[Квитанция исходного CI](evidence/release-dev14-ci-20260927.json) сохраняет
состояние своего этапа; [квитанция публикации](evidence/release-dev14-publication-20260927.json)
добавляет финальные проверки, main, теги и публичные файлы.

Core переносит отказ `verify_metadata_migration.py` при `-O`/`-OO` перед импортами.
Обычный путь, проверки UUID/данных и timeout не меняются. Два теста подтверждают
порядок отказа; причина прежнего таймаута issue #25 этим не устанавливается.
Companion и генераторы профилей добавляют явную совместимость с dev14,
сохраняя прежние версии и отказ для неизвестной версии.

Принятый ZIP: **20463189 байт**, SHA-256
`a9443557cecd9aa3b0261fc548f06877de71d0214c1756f5ee7fc4abc56ce671`.
Отдельная офлайн-установка проверила внешний хеш, 40 файлов, 30 wheels и
32 MCP-инструмента. Все 103 рабочих файла ядра совпали с локальной установкой
и рабочими файлами опубликованного dev13. Два локальных VSIX, VSIX пяти CI и релизного workflow совпали:
**209585 байт**, SHA-256
`277b28cce455d4e21fc5d647fd43f02c96d63b1dfb7e171ef64ef25bcf72851f`.

[Свежий опыт редактора с dev14](EDITOR-NATIVE-DEV14-20260927.md) выполнил
23 нативных шага на платформе 8.3.27.2342 с YAxUnit 25.12: выбранная ревизия 1 при
актуальной 2, ожидаемый baseline failure и candidate pass, чтение результата
из нового процесса и отказ новой операции после отключения профиля.
Все 909 файлов завершённого запуска, шесть исходных файлов и head сохранены;
2651 файл закреплённого редактора совпал в снимках до и после. Модель не вызывалась.

Отдельный [свежий опыт EDT с опубликованным dev13](EDT-LIVE-NATIVE-DEV13-20260927.md)
сохраняет версию своего запуска: 10 MCP-запросов с тремя ранними ошибками metadata,
36 шагов платформы, три записи, UUID и Undo пяти исходных файлов.

Подробные notes: [Core](../../releases/core/0.1.0.dev14/RELEASE_NOTES.md) и
[Companion](../../releases/companion/0.1.14/RELEASE_NOTES.md).
Core сохраняет принятый ZIP исходного commit `3d36b5a`; теги и файлы
прежних выпусков не заменены. Companion собран из main `319871c`:
[workflow 36314083559](https://github.com/DmitrL-dev/1cai-public/actions/runs/36314083559)
прошёл 67 Node-тестов и все 20 шагов. Скачанный артефакт совпал с четырьмя
подготовленными файлами; в релизе опубликованы VSIX, release.json и SHA256SUMS.
**Все семь публичных файлов двух выпусков скачаны без авторизации и сверены побайтно.**

Типовые конфигурации, live SCM, защищённый модельный маршрут и полная
self-hosted готовность не приняты.
Работа выполнена основным агентом без субагентов; нового независимого peer
review нет. Production deployment не выполнялся.

## Выпуск 27 сентября 2026 — Core dev13 и Companion 0.1.13

Опубликованы [Core dev13](https://github.com/DmitrL-dev/1cai-public/releases/tag/core-v0.1.0-dev13) и
[Companion 0.1.13](https://github.com/DmitrL-dev/1cai-public/releases/tag/companion-v0.1.13) как prerelease.
[PR #33](https://github.com/DmitrL-dev/1cai-public/pull/33) объединён в main `acfb69dadea81e7a8caec8ed7834c97f510fbb33`.
Исходные CI `36295543652` / `36295545877`, финальные CI `36297904960` /
`36297906524` и [CI main 36299757744](https://github.com/DmitrL-dev/1cai-public/actions/runs/36299757744)
подтвердили каждый **2439 Python-тестов**, **65 Node-тестов**, Go и
**24 успешных шага** без ошибок и пропусков. Все 429 локальных случаев
регрессии присутствуют в каждом JUnit; 48 предварительных ACL/runtime тестов
входят в 2439 и не прибавляются повторно.

[Исправлены](RUNTIME-DIRECTORY-STAMPS.md) кэшированные NTFS directory stamps
и ложное несовпадение DACL при записи числового SID встроенного администратора
как LA. Неуспешные первые CI и диагностическая история сохранены.
Это конкретные проверенные причины; issue #23 не закрывается для всех
исторических отказов.

Core сохраняет принятый ZIP исходного `1519d8bbf0c5aabb4e804e88640a98bacff44a93`:
SHA256 `1fb3ee3a41dd30a1efc754f41297a0ae930a1a31f994df5f9a695c7b12ac0de6`.
Архив отдельно установлен офлайн с внешним хэшем: 40 файлов, 30 wheels и
32 MCP-инструмента. Wheel/sdist/scanner и зависимости последующих CI
совпадают; другой provenance ZIP из main не заменяет принятый архив.
[Квитанция исходного CI](evidence/release-dev13-ci-20260927.json).

Companion собран из `acfb69dadea81e7a8caec8ed7834c97f510fbb33`. [Релизный workflow 36301278458](https://github.com/DmitrL-dev/1cai-public/actions/runs/36301278458)
прошёл 20 шагов, повторно проверил 65 Node-тестов, скачанный артефакт и
его четыре файла. VSIX: **209308 байт**, SHA256
`cefb0b365951ad3dd072794c414211bce0425177d75b101bb62e99f164f98d03`.

**Все семь публичных файлов скачаны без авторизации и сверены побайтно.**
[Квитанция публикации](evidence/release-dev13-publication-20260927.json)
связывает main, workflow, теги, release/asset ID и хэши. Прежние выпуски
dev12/0.1.12 сохранены.

[Нативные проверки](NATIVE-DEV13-20260927.md) связывают новые байты с service/
cleanup и отрицательным JAR-контролем, 11 шагами BSL apply43/undo42,
выбранной ревизией Companion и чтением прежнего отчёта после отключения профиля.
Дополнительный [опыт изменения метаданных](METADATA-LIVE-NATIVE-DEV13-20260927.md)
на установленном принятом CI-комплекте выполнил 36 шагов платформы/ibcmd:
Article → SKU, сохранность трёх записей и полных ссылок, возврат схемы,
восстановление пяти исходных файлов и ожидаемый failure при подмене UUID.

Проверки ограничены собственными синтетическими проектами и базами.
Новый независимый peer review не выполнялся по указанию без субагентов.
Типовые конфигурации, live SCM и полная self-hosted готовность не приняты;
production deployment не выполнялся.

## Выпуск 27 сентября 2026 — Core dev12 и Companion 0.1.12

Core dev12 из исходного коммита `a35711c` добавляет проверенный код причины отказа BSL Git-аудита
в локальный журнал. [Протокол нового установленного кандидата](SERVICE-GIT-FAILURE-REASON-DEV12.md)
и [квитанция](evidence/service-git-failure-reason-dev12-20260927.json)
фиксируют три отдельных опыта: отказ холодной установки до worker,
контролируемый `BSL_RUNTIME_MISMATCH` с прежним внешним ответом и успешный
анализ с настоящим `bsl/MagicNumber`. Исходники сохранились побайтно.
Все 103 файла установленных пакетов сверены с wheel и исходным коммитом.

Локальные сборка, offline CLI/MCP, snapshot/observer и узкие регрессии прошли.
Оба полных CI исходного кандидата завершились успешно: по 2389 Python-тестов,
63 Node-контракта, Go scanner и установленные проверки. Принятый push CI ZIP
с SHA256 `b61513c78c180fdb690e16627289780624093b33f80c77cdfac7c4b0a495b978`
прошёл отдельную офлайн-установку. [Квитанция CI](evidence/release-dev12-ci-20260927.json)
связывает исходный коммит, виртуальное слияние PR, артефакты и проверки.

Опубликованы [Core dev12](https://github.com/DmitrL-dev/1cai-public/releases/tag/core-v0.1.0-dev12)
и [Companion 0.1.12](https://github.com/DmitrL-dev/1cai-public/releases/tag/companion-v0.1.12)
как prerelease. [PR #32](https://github.com/DmitrL-dev/1cai-public/pull/32) объединён
в main `3536185`; [проверка main](https://github.com/DmitrL-dev/1cai-public/actions/runs/36289797132)
подтвердила 2389 Python-тестов без ошибок и пропусков, 63 Node-контракта, Go,
сборку и установленные сценарии. Оба CI итоговых релизных записей тоже прошли.
[Релизный workflow Companion](https://github.com/DmitrL-dev/1cai-public/actions/runs/36291879355)
завершил 20 шагов и повторно проверил 63 Node-теста. VSIX: 209030 байт, SHA256
`c40d223aa2a83c5d38a3614354acda346a5d16e234a6c3ac439c545d14d2ab7f`.

Все семь публичных файлов скачаны без авторизации и сверены побайтно.
[Квитанция публикации](evidence/release-dev12-publication-20260927.json) связывает
main, workflow, теги, идентификаторы assets и хэши.
[Манифест Core](../../releases/core/0.1.0.dev12/manifest.json) относится к прежнему
принятому CI ZIP `b61513c…` из `a35711c`; main ZIP его не заменял. Тег Companion
указывает на `3536185`. Холодная надёжность остаётся открытой в issue #23;
этот диагностический выпуск не объявляется её исправлением.

## Выпуск 24 сентября 2026 — core dev11 и Companion 0.1.11

Предыдущая пара раннего доступа: [core `0.1.0.dev11`](https://github.com/DmitrL-dev/1cai-public/releases/tag/core-v0.1.0-dev11)
и [Companion `0.1.11`](https://github.com/DmitrL-dev/1cai-public/releases/tag/companion-v0.1.11).
Core исправляет запись полных Windows file ID в запечатанном архиве нативных
запусков: большие значения сохраняются без потери старших битов, а повторная
проверка отклоняет подмену файла. [Манифест](../../releases/core/0.1.0.dev11/manifest.json)
привязывает принятый push-CI ZIP к исходному коммиту `441e838` и SHA256
`9351d2b8790a358f66931a3067e8ba1823b61b7ca6b97989bb430f8fd124441a`.
Офлайн-проверка принятого ZIP подтвердила 40 файлов, 30 зафиксированных wheels
и 32 MCP-инструмента. [Push](https://github.com/DmitrL-dev/1cai-public/actions/runs/35949352582),
[PR](https://github.com/DmitrL-dev/1cai-public/actions/runs/35949391693)
и [CI объединённого main](https://github.com/DmitrL-dev/1cai-public/actions/runs/35955558552)
завершились успешно; JUnit каждого из этих прогонов содержит 2331 Python-тест
без ошибок и пропусков. Node, Go, сборка комплекта и установленные проверки
тоже прошли.

VSIX Companion размером 208753 байта имеет SHA256
`916e1311a5bd8ea43c05e7220c547239bb056a963b85ab7746a13ff8e67f83d5`.
[Релизный workflow](https://github.com/DmitrL-dev/1cai-public/actions/runs/35958567239)
повторно собрал расширение, сверил хэш и размер с манифестом, проверил
скачанный артефакт и создал черновик. После отдельной сверки трёх файлов
черновик опубликован как prerelease. Профиль выбирает
установленный core dev11 явно; старые профили не переписываются.

После подготовки релиза установленный **принятый CI ZIP** прошёл
[ограниченный нативный сценарий BSL apply/Undo](PROPOSAL-LIVE-APPLY.md#installed-dev11-follow-up-on-native-1c)
в отдельной собственной файловой базе на платформе 8.3.27.2342. Все 11 нативных шагов
завершились с кодом 0; приложение вернуло 43 после применения и 42 после Undo.
Полный inventory шести исходных файлов восстановлен по хэшам, UUID сохранены,
модель не вызывалась. [Машинная квитанция](evidence/proposal-live-native-dev11-20260924.json)
связывает публичный ZIP, установленный wheel, платформу и результаты. Полный
dump платформы побайтно не совпадает из-за `ConfigDumpInfo.xml`; это не
заявляется как полная нативная приёмка.

После публикации этой пары [Companion 0.1.11 с установленным core dev11](EDITOR-TESTS.md#опубликованные-companion-0111-и-core-dev11--24-сентября-2026)
прошли отдельный сценарий в extension host: выбрана ревизия 1 при актуальной
ревизии 2, baseline дал один ожидаемый failure, candidate — один passed в
отдельной файловой базе с YAxUnit. Второй процесс редактора после отключения
профиля прочитал прежний отчёт без нового запуска. Исходный модуль и head
сохранились, модель не вызывалась. [Квитанция](evidence/tests-editor-dev11-20260924.json)
связывает публичный VSIX, установленный core, платформу и локальные отчёты;
runtime VS Code целиком не закреплён и не аттестован извне.
Позднейший [повтор на новом проекте](EDITOR-RUNTIME-PIN-DEV11.md) подтвердил
совпадение состава, размеров и SHA256 всех 2473 файлов локальной установки
VS Code в снимках до первого и после второго процесса редактора; системная
среда и внешний хост этим не аттестованы.

Установленный Core dev11 дополнительно прошёл
[нативный консольный прогон Source Observer](SERVICE-CONSOLE-NATIVE-DEV11.md)
на новом собственном BSL-проекте: первый процесс создал один report, повторный
не создал дубликат, а чужой project ID получил ограниченный отказ. Проверка
сверила 92 файла установленного пакета с wheel релиза и сохранила
[квитанцию](evidence/service-console-native-dev11-20260924.json).
Windows SCM при этом не использовался.

Следующий [локальный нативный прогон GitAuditWorker](SERVICE-GIT-NATIVE-DEV11.md)
с настоящим BSL-LS подтвердил `analyzed`/`unchanged` и два finding на новом
коммите с пустым обработчиком. Одновременно первый цикл на новых каталогах
runtime отказал с `BSL_INPUT_CHANGED` без успешного owner report; паузы 5 и
30 секунд на отдельных свежих runtime не устранили отказ. Позднейшие
контрольные вызовы самого native-адаптера после новых установок, включая серию
3/3 первых успешных анализов, не воспроизвели его. Они не заменяют первый цикл
GitAuditWorker и не устанавливают причину расхождения. [Ограниченная квитанция](evidence/service-git-native-dev11-20260924.json)
и [issue #23](https://github.com/DmitrL-dev/1cai-public/issues/23) фиксируют
обе стороны наблюдения и незакрытую приёмку свежей установки.

Позднейшая [повторная проверка полного worker на двух новых runtime](SERVICE-GIT-COLD-RECHECK-DEV11.md)
25 сентября дала первые `analyzed` для schema 3 и schema 2, а затем циклы без
повторного `analyzed`. Оба runtime и профиля были новыми, но проект и snapshot —
уже существовавшими на том же Windows-хосте. [Ограниченная квитанция](evidence/service-git-cold-recheck-dev11-20260925.json)
связывает входные хэши, outbox и журнал. Эти два успеха показывают
непостоянство прежнего отказа полного цикла; причина `BSL_INPUT_CHANGED`
по-прежнему неизвестна, issue #23 и холодная приёмка остаются открытыми.

[Проверка девяти новых регистраций проекта](SERVICE-GIT-NEW-PROJECT-DEV11.md)
25 сентября обнаружила ещё один первый отказ полного schema 2 worker: публичный
CLI вернул `SERVICE_WORKER_FAILED`, журнал `GIT_ANALYZER_INCOMPLETE`, outbox
`fatal` без owner report. Повтор того же runtime дал `analyzed`; шесть других
проектов с диагностическим hook и два проекта через обычный CLI прошли первые
циклы с настоящим `bsl/MagicNumber` finding. [Новая ограниченная квитанция](evidence/service-git-new-project-dev11-20260925.json)
разделяет эти входы и результаты. Внутренняя причина именно нового отказа не
записана, поэтому его нельзя автоматически назвать `BSL_INPUT_CHANGED`.
Холодная приёмка и issue #23 остаются открытыми.

[Дополнительная трасса холодной очистки](SERVICE-GIT-CLEANUP-TRACE-DEV11.md)
на новых проектах обнаружила ещё один публичный первый `fatal` без
зафиксированного внутреннего `reason` и несколько отказов локальной
диагностической копии с `BSL_CLEANUP_FAILED`. В одном отказе Java завершилась
успешно, а запись по пути потомка, ранее прошедшего `delete_verified`
(пометку на удаление), появилась в первом перечислении родителя, затем
отсутствовала в повторном и новом; повторное открытие вернуло WinError `2`.
Идентичность этой записи с помеченным объектом не сравнивалась.
[Квитанция](evidence/service-git-cleanup-trace-dev11-20260925.json)
связывает первые циклы, хэши полных FileStamp 579 объектов runtime и
отдельный прерывистый WinError `5` публичного installer. Причина исходного
`BSL_INPUT_CHANGED` и точный механизм задержки удаления не доказаны.
Продуктовый код не менялся; issue #23 и холодная приёмка остаются открытыми.

[PR #30](https://github.com/DmitrL-dev/1cai-public/pull/30) с этой трассой
объединён в `main` коммитом `04a5f93cb9a8b36767d9bbc31b152c92f92e28d0`.
[Push CI](https://github.com/DmitrL-dev/1cai-public/actions/runs/36055682067),
[PR CI](https://github.com/DmitrL-dev/1cai-public/actions/runs/36055687455)
и [postmerge main CI](https://github.com/DmitrL-dev/1cai-public/actions/runs/36060068341)
завершились `success`; каждый JUnit содержит 2331 тест, 0 failures, errors и
skipped. ZIP JUnit postmerge run (artifact `10835378472`) совпал с digest GitHub:
SHA256 `4736d6f4c5eca0ebc588418d4f6ed58fc133c110b0de41497f161f7f13b947a9`.
Повторно скачанный 25 сентября публичный ZIP Core dev11 сохранил размер
20 457 961 байт и SHA256
`9351d2b8790a358f66931a3067e8ba1823b61b7ca6b97989bb430f8fd124441a`,
точно как в манифесте релиза. Эти проверки подтверждают текущий опубликованный
артефакт, два CI на head PR #30 и postmerge CI на merge-коммите, но не
устраняют причины
[холодного отказа](https://github.com/DmitrL-dev/1cai-public/issues/23) и
[редкого timeout CI](https://github.com/DmitrL-dev/1cai-public/issues/25).

Отдельный [нативный прогон schema 3](SERVICE-GIT-SCHEMA3-NATIVE-DEV11.md)
на уже использованном runtime подтвердил автономный захват нового snapshot
после Git-коммита, `git_source_verified` owner report и второй цикл без новой
записи outbox. Это один синтетический модуль в console mode; холодный runtime
и Windows SCM он не квалифицирует. [Квитанция schema 3](evidence/service-git-schema3-native-dev11-20260924.json)
связывает установленный dev11 с commit, snapshot и исходным модулем.

Базовый публичный `main` перед этой синхронизацией checkpoint —
[`325e9892350ac5ae0b1ccf9dee4f16b80edfd715`](https://github.com/DmitrL-dev/1cai-public/commit/325e9892350ac5ae0b1ccf9dee4f16b80edfd715).
[Postmerge Windows CI](https://github.com/DmitrL-dev/1cai-public/actions/runs/36005364585)
завершился `success`: JUnit artifact `10811459491`, ZIP SHA256
`8531d38f0dd7d09cdcb902a9462c738c3c279cccf475f775b3d482f3a96e1bcc`
сверен с digest GitHub, 2331 тест, 0 failures/errors/skipped. Редкий timeout
одного теста на более раннем commit остаётся открытым в
[issue #25](https://github.com/DmitrL-dev/1cai-public/issues/25); последующие
зелёные прогоны не доказывают отсутствия этой нестабильности.

Типовые `.cf/.cfe`, расширения, формы/СКД, живая рабочая ИБ, внешний
конкурентный writer, публичный HTTPS/DNS и служба Windows остаются вне
принятого охвата. Production deployment требует отдельной приёмки и разрешения
владельца. Байтная воспроизводимость ZIP между Windows-машинами также не
заявляется: совпали 39/41 внутренних файлов, включая wheel/sdist/scanner, а
два provenance-файла различались.

## Предыдущий выпуск 23 сентября 2026 — core dev10 и Companion 0.1.10

Предыдущая пара раннего доступа: [core `0.1.0.dev10`](https://github.com/DmitrL-dev/1cai-public/releases/tag/core-v0.1.0-dev10)
и [Companion `0.1.10`](https://github.com/DmitrL-dev/1cai-public/releases/tag/companion-v0.1.10).
[Манифест core](../../releases/core/0.1.0.dev10/manifest.json) привязывает
ZIP с SHA256 `11d5f8e850eec13d9a67c9cd1985db212a076e882b8794cb790fb7ac2dbee4e3`
к исходному коммиту `ef0501b` и успешным [push](https://github.com/DmitrL-dev/1cai-public/actions/runs/35827291776)
и [PR](https://github.com/DmitrL-dev/1cai-public/actions/runs/35827295021)
прогонам Product CI. В обоих JUnit — 2327 Python-тестов без ошибок и пропусков;
Node и Go, воспроизводимая сборка, офлайн-установка, snapshot comparison и
observer прошли. Независимая проверка ZIP на фиксированном томе сверила 40
файлов и открыла 32 MCP-инструмента. Wheel из ZIP установлен отдельно и прошёл
пять локальных TLS-тестов. VSIX размером 208263 байта совпал с зафиксированным
SHA256 `b136bc63c63130d61709724f7e52904eb549120016372caee7df330f93193f25`.

Dev10 добавляет ASGI-границу `POST /notifications` к durable digest-приёмнику.
Локальная отправка через TLS проверена с Uvicorn `0.52.4` и
`httptools==0.8.0`; другой HTTP-парсер требует собственной wire-проверки.
Публичный адрес, DNS, сертификаты, секреты, Windows-служба, восстановимое
событие и бизнес-обработка ровно один раз не приняты. Выпуск не разрешает
production deployment и не квалифицирует типовые конфигурации или живую ИБ.

После публикации установленный core dev10 из принятого ZIP также прошёл
[нативную проверку BSL apply/Undo](PROPOSAL-LIVE-APPLY.md#installed-dev10-follow-up-on-native-1c)
на новой собственной файловой базе на платформе 8.3.27.2342. Применённый модуль вернул
43, после Undo и повторной загрузки — 42; 11 шагов завершились без ошибки,
исходный inventory и UUID сохранились. [Машинная квитанция](evidence/proposal-live-native-dev10-20260923.json)
связывает артефакт релиза, установленную версию, платформу и результаты. Это
дополнительная проверка после выпуска; опубликованные ZIP и манифест не менялись.
Один синтетический модуль не квалифицирует типовые конфигурации или живую ИБ.

Установленный Core dev10 после выпуска прошёл ещё одну сквозную проверку:
[свежий EDT/MCP preview → live Designer XML writer → платформа с YAxUnit → CAS undo](EDT-LIVE-NATIVE-DEV10.md).
EDT 2026.1.3 действительно создал новый preview в собственном тестовом
профиле; пять native шагов завершились с кодом 0, пять положительных
бизнес-фаз прошли, а чужой UUID вызвал ожидаемый failure. Полный inventory
пяти файлов после Undo совпал с исходным. Подробные границы и
[машинная квитанция](evidence/edt-live-native-dev10-20260924.json) доступны
отдельно; опубликованный ZIP и манифест не менялись.

Опубликованный Companion 0.1.10 также прошёл отдельный
[сценарий редактор → установленный core dev10 → платформа с YAxUnit](EDITOR-TESTS.md):
редактор выбрал сохранённую ревизию 1 при актуальной ревизии 2, baseline дал
один ожидаемый failure, candidate — один passed в отдельных файловых базах.
Новый процесс редактора после отключения профиля прочитал тот же результат без
повторного запуска. [Ограниченная квитанция](evidence/tests-editor-dev10-20260923.json)
связывает публичный VSIX, установленный wheel, платформу, профиль, отчёты и
тестовый harness. Это локальное синтетическое доказательство; runtime редактора
не полностью закреплён, а live apply и типовые конфигурации не проверены.

## Предыдущий выпуск 23 сентября 2026 — core dev9 и Companion 0.1.9

Предыдущая пара раннего доступа: core `0.1.0.dev9` и Companion `0.1.9`.
[Манифест core](../../releases/core/0.1.0.dev9/manifest.json) привязывает
архив, wheel и sdist к точному коммиту `d0a86f6e` и успешному
[Product CI](https://github.com/DmitrL-dev/1cai-public/actions/runs/35812232162).
Два запуска CI для этого коммита завершились успешно; push-отчёт содержит
2298 Python-тестов без ошибок и пропусков, Node и Go проверки прошли.
Скачанный ZIP отдельно подтвердил SHA256, инвентарь и офлайн-работу
установленных CLI/MCP на фиксированном локальном томе; доступно 32 инструмента.

Dev9 включает ограниченные live writers для одного Designer XML
`rename_catalog_attribute` и одного существующего BSL-файла. Их журнал,
Undo и Recover проверяют привязку операции, исходный inventory и sealed
backup; прерванные временные квитанции согласуются после проверки. Для
атомарной замены исходное дерево и state-root должны быть на одном томе.
Companion 0.1.9 добавляет профиль dev9; новая
[крупная схема](../assets/how-rentgen-works.svg) объясняет путь от выгрузки до
решения о правке. Это не полная продуктовая приёмка и не production deployment.

После публикации dev9 установленный core из принятого офлайн-ZIP прошёл
[связанную нативную проверку прямого BSL writer](PROPOSAL-LIVE-APPLY.md#installed-dev9-and-native-1c-check)
на новой собственной файловой базе на платформе 8.3.27.2342. Применённый исходник дал
результат приложения 43, после Undo и повторной загрузки — 42; обе проверки
конфигурации и UUID прошли, полный исходный inventory восстановлен. Точная
[машинная квитанция](evidence/proposal-live-native-dev9-20260923.json) связывает
артефакт релиза, установленную версию, платформу и 11 нативных шагов. Это
один синтетический модуль; матрица типовых конфигураций и живая ИБ не приняты.

## Контракт core dev10 — локальный HTTPS-приём уведомлений

В опубликованном core dev10 `NotificationReceiverASGI` предоставляет точный маршрут
`POST /notifications` поверх существующего SQLite-приёмника. До записи
проверяются переданные ASGI заголовки, `Content-Length`, лимит и завершение тела,
HTTPS-схема и успешный lifespan startup. Проверенный host закрепляет
Uvicorn/httptools и отклоняет неоднозначные заголовки ещё при HTTP-разборе;
`h11` для этого контракта не принят. Локальный TLS тест отправляет
уведомление действующим `WebhookAdapter`, проверяет сертификат, отказ обычного
HTTP и повтор после открытия базы заново. Принятие 204 означает сохранённую
квитанцию с хэшем, а не обработанное бизнес-событие. Публичный адрес,
сертификаты, секреты и Windows-служба требуют отдельной приёмки. Dev10 имеет
собственный CI, проверенный офлайн-комплект и отдельный GitHub Release;
предыдущий dev9 не содержит ASGI-границу.

## Дополнение к кандидату 15 сентября 2026 — receiver core

В текущем development-кандидате появился bounded receiver-side контракт для
Git watcher outbox. `NotificationReceiver` проверяет bearer-токен, строгий
idempotency key, JSON/UTF-8 и лимит тела, а затем сохраняет только canonical
payload digest в schema-versioned SQLite. Повтор того же ключа с тем же envelope
даёт `duplicate`/204, повтор с другим envelope — `conflict`/409; параллельные
повторы сериализуются транзакцией. Проверяются определения таблиц/индекса,
все receipts и отсутствие неожиданных triggers/views; unsafe paths/sidecars,
исчерпанный лимит и недоступное состояние блокируют запрос. Локальный injected
outbox round trip подтверждает повтор после потерянного ответа и открытия
receiver заново. Сохраняется digest receipt; обработка бизнес-события в той же
транзакции и восстановимое тело события отсутствуют. Core не открывает
сокет и не регистрирует Windows-службу: live HTTPS endpoint, TLS/DNS policy,
secret provisioning и SCM deployment ещё требуют host-specific приёмки.

## Дополнение к кандидату 15 сентября 2026

В текущем кандидате появился отдельный bounded live writer для одного
поддержанного сценария `rename_catalog_attribute` в одном базовом
`designer_xml` слое. Он принимает только уже прошедший read-only preflight,
сохраняет sealed intent/result journal вне исходника, сериализует операции OS
lock, проверяет CAS по байтам, публикует изменения атомарно и поддерживает
явные `undo`/`recover` к исходному состоянию. CLI и MCP вызывают один и тот же
контракт; неизвестные пути, независимая или неподтверждённая нормализация,
расширения, формы/СКД и типовые
конфигурации остаются fail-closed. Это первая принятая файловая live-граница,
но не native writer для EDT/Конфигуратора или информационной базы.

Для текущей development-ветки schema 3 добавляет bounded
автономную подготовку snapshot доверенным локальным scanner перед Git-аудитом:
права и ancestry проверяются до capture, подготовленный Git observation
перепроверяется перед анализом, unchanged-события не заполняют outbox, а
matching owner receipt переиспользуется после рестарта. Повреждённый durable
commit отклоняется до capture; schema 1/2 и прежние scheduler defaults сохранены.
Проверены race, отзыв прав, restart, recovery, scheduler stop и forwarding
политики уведомлений. Это по-прежнему bounded/read-only режим: live SCM,
запись в рабочую конфигурацию и exactly-once доставка не приняты.

Для принятого commit `4cb07f29111c75e883ec17682b1395dfa9f9a84e`
(tree `01c6b0888e6de7a423144cef918d4f0c5f002fff`) локальный
`python -m pytest -q` завершился: **2203 passed, 3 skipped** за 1552,29 с.
Три Windows symlink-теста ожидаемо пропущены из-за WinError 1314.
На момент этой сверки Product CI для этого SHA ещё выполнялся:
[push](https://github.com/DmitrL-dev/1cai-public/actions/runs/34947939321) и
[PR](https://github.com/DmitrL-dev/1cai-public/actions/runs/34947943381).
Эти результаты относятся только к указанному commit и не подтверждают
CI последующих изменений или production-готовность.
Рыночная карта проверена 15 сентября по первичным источникам и обновлена в
[COMPETITOR-MATRIX.md](COMPETITOR-MATRIX.md); open/self-hosted/headless и
model-agnostic по отдельности не считаются уникальным преимуществом.

В текущем блоке `edt-inventory` получил профиль `edt_identity_v2` для реальной
формы EDT `MetaDataObject/*.xml`: UUID и имена корневых объектов и прямых
`ChildObjects` проверяются в namespaced XML, а отдельные формы/команды получают
владельца только из уже проверенного родительского descriptor-файла. Legacy
`.mdo` продолжает обслуживаться профилем v1; смешение форматов, неизвестные
UUID-контейнеры и отсутствующий владелец отклоняются. Это read-only evidence;
bounded live writer покрывает только отдельный `designer_xml` сценарий выше и
не означает полную поддержку форм/СКД.

## Дополнение к кандидату 14 сентября 2026

Для кандидата `1a1015b12b7d2271a56ec821c1037dd56a128064` собрано 1936 тестов;
полный локальный прогон дал 1933 успешных теста и 3 ожидаемых пропуска на Windows
без права создавать симлинки. Эти числа привязаны к указанному SHA и не
подменяют проверку последующих изменений. Product CI запускается для
каждого SHA в [публичном workflow](https://github.com/DmitrL-dev/1cai-public/actions/workflows/core-ci.yml).
Три Windows symlink-теста могут
пропускаться из-за отсутствия privilege. Кандидат включает bounded foreground
service-host, explicit SCM installer planning и явную freshness-policy для
runtime-метрик поверх публичного owner-report CLI с проверкой опубликованного snapshot и выделенным
`<state-root>\owner-reports`, immutable receipts и bounded summary для списка.
Read-only EDT inventory теперь связывает проверенные UUID, прямых XML-владельцев
и декларацию слоя с `SourceRef`. Эти partial evidence доступны через
[`edt-inventory`](EDT-INVENTORY-IDENTITY.md#local-cli): явный опубликованный
snapshot, только `project:read`, ограниченные входы и JSON до 8 MiB, без записи
или native-вызовов. Three-way plan дополнительно показывает
атомарные UUID-bound области BSL, форм и СКД с явными
`supported`/`conflict`/`unsupported` причинами, а для доказанно раздельных
изменений прямых Designer `Properties` — bounded in-memory candidate с
сохранением XML-фрагментов. Для выбранных EDT Catalog `.mdo` добавлено
read-only child-owner evidence: UUID реквизита, непосредственный owner, XML
location и детерминированные structural hashes; смена владельца или типа
отклоняется до классификации. Эти возможности собраны в wheel и
sdist и не меняют live source или информационную базу. Owner report теперь можно собрать
из durable observer findings командой `owner-report-build`, без ручного JSON;
оба runtime loader-а читают
retained-файл по исходному no-follow локатору без предварительного
`Path.resolve()`. Runtime register export adapter проверяет context,
rows↔metrics и canonical source digest; SARIF adapter
импортирует только attested bounded subset внешнего отчёта.

Отдельно на собственной синтетической EDT-фикстуре проверен нативный
`ibcmd`-цикл `infobase create → config import → config export` с сохранением
UUID справочника, реквизита и формы; [сводка и границы](EDT-COMMAND-BOUNDARY.md).
Это evidence для конкретной среды и fixture, а не продуктовый исполнитель.

В этом срезе добавлены schema 2/3 composition root для bounded Git → BSL →
findings/outbox → owner-report аудита и frozen retained-register producer для
одного offline runtime export. Schema 3 также подготавливает принадлежащий
snapshot локальным scanner перед аудитом. Оба режима по умолчанию fail-closed и
не включают запуск платформы, сеть или произвольный процесс.

Native EDT adapter теперь принят для повторения выбранного preview и apply/undo
в новой принадлежащей файловой копии: admission выполняется до его журналов,
readback связывает native preview и workspace receipt, а после undo проверяется
исходный inventory. Это не запись в рабочую конфигурацию и не live apply.

Отдельно [проверен консольный запуск Source Observer установленного Core dev10](SERVICE-CONSOLE-NATIVE-DEV10.md):
новый собственный проект и BSL-модуль дали один snapshot и durable report;
перезапуск не создал дублей, чужой project ID был отвергнут, а lease и источник
сохранились. [Квитанция](evidence/service-console-native-dev10-20260924.json)
связывает результат с точным ZIP/wheel/scanner релиза. Это проверка отдельного
процесса в console mode, без установки службы в SCM.

В этом срезе three-way materializer принимает только доказанно раздельные
прямые BSL `Properties`: результат ограничен исходными XML-фрагментами и
bounded digest, а формы, СКД, расширения и неизвестные области остаются
блокирующими. Workspace receipts получили привязку к root/marker, строгую
проверку соседних и подменённых журналов, явную legacy-политику и Windows
admission mutex с одинаковой identity для обычного и `\\?\\` пути. CLI может
показать bounded список объединённых BSL-областей без выдачи их payload.

Приёмка остаётся частичной: продуктовая запись в рабочую
конфигурацию, типовые `.cf/.cfe`, полноценная семантика расширений, BSL/форм/СКД
round-trip, live SCM daemon/deployment, внешняя доставка уведомлений и Spectorn
adapter ещё не подтверждены. Native ServiceMain/SCM boundary теперь есть как
mocked adapter proof, но это не live service acceptance. До таких evidence
нельзя объявлять dev9 production-ready.

Для dev9 выполнен [эксперимент редактирования метаданных
через EDT](EDT-METADATA-EXPERIMENT.md): реквизит и поле формы, каскадное
переименование, проверка экспорта платформой и восстановление тестового проекта.
Отдельно [проверена сохранность трёх записей](METADATA-MIGRATION.md) при импорте,
переименовании и возврате схемы на собственном примере в клиенте с YAxUnit.
Продуктовый preview уже связывается с бизнес-доказательством; [журнал подготовки
apply](METADATA-APPLY.md) проверяет точный preview, head, права и живые байты.
[Workspace writer](METADATA-WORKSPACE.md) применяет candidate и выполняет undo
с проверкой inventory только в отдельно принадлежащей копии. Перед undo проверяется
полный backup; он сохраняется при отмене и её явном восстановлении к original.
Отдельный OS lock сериализует apply/undo/recovery вызовы самого workspace API.
Внешняя конкурентная запись между проверкой и заменой файлов пока не защищена;
новый writer защищает только явно поддержанный `designer_xml` source tree и не
меняет native EDT/Конфигуратор или информационную базу.
Выпуски dev8/0.1.8 этой возможностью не дополняются задним числом.

В core `0.1.0.dev8` доступны сравнение снимков и
[observer выгрузки](OBSERVER.md). Проверены отдельные процессы установленного
wheel с реальным scanner: блокировка конкурирующего worker, освобождение после
завершения процесса, сохранённые отчёты и отсутствие повторного захвата
неизменных источников. Восстановление после публикации и отзыв прав покрыты
регрессионными тестами. Это часть O1, без диагностики качества и бизнес-метрик.
Историческая пара раннего доступа: core dev8 и companion 0.1.8.
[Манифест](../../releases/core/0.1.0.dev8/manifest.json) фиксирует коммит сборки
и хэши; [проверка выпуска](evidence/release-dev8.json) — доставку и установку.
Сборка офлайн-комплекта теперь доступна в публичном репозитории: две сборки
wheel/sdist/scanner совпали побайтно, комплект с 30 wheels зависимостей прошёл
установку без индекса пакетов и сценарий CLI/MCP в новом окружении.
[Инструкция](CORE-OFFLINE-KIT.md) и [хэши проверки](evidence/core-kit-dev8-windows-py311.json)
относятся к конкретному commit; это не проверка на чистой машине и не полный выпуск.
Для dev8 собран companion 0.1.5 разработки с проверкой сохранённой версии
черновика установленной платформой и чтением результата по UUID. Проверены настоящий
клиент 8.3.27.2342 и открытие отчётов в новом процессе VSCodium;
[границы проверки](EDITOR-PLATFORM-CHECK.md) сохраняются.
Companion 0.1.7 разработки добавляет BSL-проверку сохранённой версии и чтение
отчёта после перезапуска. Реальный редактор подтвердил замечание в старой версии
и чистую диагностику исправленной версии; [условия и границы](EDITOR-BSL-CHECK.md).
YAxUnit 25.12 подтвердил fail/pass одного синтетического теста на новой базе
8.3.27.2342. Клиент платформы возвращает 0 даже при провале теста, поэтому проверяется
точный JUnit и отдельный exitCode. [Профиль и ограничения](YAXUNIT-PLATFORM-PROFILE.md):
В dev8 подтверждены [регистрация профиля и запуск предложения через установленный CLI](TEST-PROFILES.md): две отдельные базы, fail/pass, восстановление результата и запрет нового запуска отключённого профиля. В [companion 0.1.8](EDITOR-TESTS.md) реальный редактор проверил историческую версию при наличии более новой и восстановил отчёт после отключения профиля без нового запуска. Приёмка на типовых конфигурациях пока не выполнена.

Нативные проверки используют [владение деревом процессов, общий слот проекта и контроль диска](NATIVE-RESOURCES.md). На установленной платформе подтверждены отказ конкурентному запуску и очистка служебных журналов ibcmd: вместо 1,12 ГБ осталось около 44 МБ. Для retained-run добавлены явные admin-only CLI/API архивирование и audit с сохранением баз и отчётов; архив освобождает только логический слот, физический reclaim и изоляция BSL от ОС остаются открытыми задачами.

| Компонент | Подтверждено | Ограничение |
| --- | --- | --- |
| Core 0.1.0.dev10 | Всё принятое в dev9; ASGI-приём `POST /notifications`, durable digest-квитанция, локальная TLS-проверка установленного wheel, отдельная нативная проверка BSL apply/Undo и [console mode Source Observer](SERVICE-CONSOLE-NATIVE-DEV10.md) после выпуска | Требует отдельно настроенного Uvicorn/httptools host; публичный HTTPS/DNS/SCM deployment, типовые конфигурации и живая ИБ не приняты |
| Companion 0.1.10 | Побайтно воспроизводимый VSIX, профиль для dev10, сохранение ранее поддержанных сценариев редактора; отдельный нативный editor-to-platform прогон опубликованного VSIX с установленным core dev10 и восстановлением отчёта | Требует нового доверенного профиля; проверен один синтетический модуль, runtime редактора не полностью закреплён, типовые конфигурации и live apply не приняты |
| Core 0.1.0.dev9 | Отдельная установка, снимки, исходники, граф, права, черновики, MCP, BSL; ограниченные live writers и нативная проверка BSL apply/undo на собственном синтетическом проекте | Windows x64 / Python 3.11; типовые конфигурации и живая ИБ не приняты |
| Companion 0.1.9 | Сборка VSIX с фиксированным SHA256, просмотр и сравнение, локальная правка, чтение квитанций | Требует доверенного отдельного профиля |
| Локальная модель | Один искусственный сценарий Qwen3.5:9b с независимой проверкой BSL | Не доказывает качество на произвольных задачах |
| Ежедневная разработка dev8 | AI-правка, ручное исправление новой ревизией, конфликт версий, нативная проверка и восстановление проверены в редакторе | [AI-ошибка сохраняется](DAILY-DEVELOPMENT-ACCEPTANCE.md); [исправление человеком проверено](MANUAL-DRAFT-EDIT.md). Синтетический YAxUnit принят отдельно; бизнес-покрытие и применение не приняты |
| Установленная платформа | 8.3.27.2342: нативный общий модуль, проверка ошибочного BSL, исполнение 42 → отказ/42 → исправление/43, сохранение UUID; отдельная запись/чтение/переименование/удаление данных в синтетическом каталоге ([evidence](NATIVE-BUSINESS-ROUNDTRIP-20260913.md)) | Собственные синтетические сценарии; [полная приёмка не завершена](PLATFORM-ACCEPTANCE.md) |
| Прямое изменение метаданных | EDT preview Article → SKU, два diff, проверка UUID/формы, сохранность трёх записей при миграции/возврате; owned `ibcmd` create/import/export round-trip с structural evidence; preflight и workspace writer с проверкой inventory, backup, re-read, undo conflict, привязанными receipts, legacy policy и явным recovery; native business roundtrip и product apply/undo receipt подтверждены для отдельной принадлежащей копии; bounded live Designer XML apply/undo на зарегистрированном дереве прошёл [сквозную проверку установленного dev10 и платформы с YAxUnit](METADATA-LIVE-NATIVE-DEV10.md) на синтетическом owned source; direct BSL proposal writer добавлен для одного существующего файла с journal/CAS/recovery и тестами | Обновление живой ИБ через EDT или клиент платформы, внешний concurrent CAS, произвольные `.cf/.cfe`, расширения, формы/СКД и матрица типовых конфигураций не приняты |
| Обновления конфигураций | Path-bytes и UUID-aware Designer XML three-way plan с bounded хэшами, явными конфликтами и evidence по прямым свойствам (`same_change`/`disjoint_changes`/`overlap_conflict`); для квалифицированного `disjoint_changes` прямых `Properties` доступен in-memory candidate с сохранением namespace/QName и digest; для BSL есть bounded composite merge с owner/path binding; для выбранных EDT Catalog `.mdo` есть read-only child-owner evidence и fail-closed transfer/type checks, а EDT identity plan сравнивает partial UUID/owner/layer evidence | Расширения, полный BSL/формы/СКД round-trip, полноценная схема Designer, типовые конфигурации, тестовая база, backup/rollback, native validity и запись three-way candidate не приняты |
| Проверка предложения платформой | В dev8: установленный CLI проверил корректное/ошибочное BSL-предложение на сохранённой конфигурации; в исходной ветке после dev8 compile/YAxUnit API используют bounded native admission/retention ([границы](NATIVE-RESOURCES.md)) | Один Designer XML слой; компиляция без бизнес-тестов и применения |
| Observer | Опрос выгрузки, journal/recovery и durable findings; [установленный Core dev10 выполнил console mode](SERVICE-CONSOLE-NATIVE-DEV10.md) в отдельном процессе с первым report, повторным запуском и bounded отказом; schema 2/3 composition root связывает GitWatcherScheduler, read-only BSL Git adapter, owner-report store и atomic local outbox с bounded cooperative stop; schema 3 добавляет trusted snapshot capture, ancestry/race/revocation gates и receipt reuse; per-commit snapshot binding, bounded Git/snapshot source evidence, read-only BSL-LS adapter, bounded SARIF subset, native ServiceMain/SCM boundary proof, явный SCM installer plan и receiver-side SQLite idempotency/conflict contract | Нет live SCM deployment/daemon acceptance, public HTTPS/DNS host acceptance (local TLS receiver dev10 checked separately), полного Git tree/temporal evidence, producer-specific Sonar/Vanessa/YAxUnit execution и общей приёмки O1 |
| Бизнес-отчёты | Bounded owner-report schema с quality/runtime provenance, durable immutable receipts и fail-closed incomplete/not_available статусами; quality не публикуется без явной binding; `owner-report-build` собирает отчёт из durable observer findings; runtime loader проверяет период и freshness; onec-register-export-v1 adapter и frozen retained-register producer связывают rows↔metrics, canonical source digest, период и expected metric set | Сбор данных из работающей платформы, независимая методика O2 и commit↔snapshot/runtime evidence не приняты; числовые бизнес-метрики не объявляются достоверными только по offline fixture |
| Spectorn в адаптере | Не подключён | Защита трафика этого сценария не подтверждена |

Первоначально в публичное дерево перенесён source distribution core dev7;
перечень исходных файлов и хэшей — `releases/public-source-import.json`.
Локальные пути, ключи и журналы проектов не являются частью поставки.
Тесты адаптированы для запуска из самостоятельного публичного checkout.

Приёмка расширения и её границы описаны в [EDITOR-REPAIR-ACCEPTANCE.md](EDITOR-REPAIR-ACCEPTANCE.md).
Указанные там локальные отчёты — свидетельства разработки, а не включённые
в репозиторий пользовательские данные. Автоматические проверки публичного дерева
доступны в GitHub Actions; выпуск компонента проходит отдельную проверку хэша.

## EDT identity plan — 15 сентября 2026

Для трёх сохранённых inventory добавлен [EDT identity three-way plan](EDT-IDENTITY-THREE-WAY.md)
и read-only CLI `edt-inventory-plan`: проверенные bindings UUID/owner/layer,
явные конфликты и unsupported-причины, ограничение JSON 8 MiB. Это сравнение
предоставленного partial evidence без материализации или native validation.

## Native apply/undo и бизнес-данные — 15 сентября 2026

В этот же день повторно подтверждена установленная платформа: native
Designer XML/BSL сценарий и YAxUnit 25.12 fail/pass завершились на новых
файловых базах; хэши и коды шагов сохранены в
[native evidence](evidence/native-platform-8.3.27.2342-20260915.json) и
[YAxUnit evidence](evidence/yaxunit-25.12-platform-20260915.json). Это усиливает
матрицу версии 8.3.27.2342, но не расширяет её до типовых конфигураций, форм,
поставщика или rollback.

Связанный запуск `metadata_native_apply` и платформы с YAxUnit теперь сохранён в
[METADATA-NATIVE-BUSINESS.md](METADATA-NATIVE-BUSINESS.md) и его
[машинной квитанции](evidence/metadata-native-apply-business-20260915.json).
Apply выполнен в новой принадлежащей рабочей копии, после чего CAS undo и
recovery вернули исходный inventory; рабочее дерево не изменялось. На тех же
байтах платформы 8.3.27.2342 и YAxUnit 25.12 подтвердили три записи и положительные
переходы схемы, а намеренно изменённый UUID дал ожидаемую ошибку данных.

Это закрывает только доказательство owned-copy apply/undo и привязку receipt к
бизнес-проверке. Отдельно bounded live Designer XML apply/undo проверен на
зарегистрированном дереве принадлежащего профиля; обновление живой ИБ,
произвольные `.cf/.cfe`,
расширения, формы/СКД и полная матрица типовых конфигураций остаются отдельными
блокирующими направлениями.

## Прямая запись Designer XML установленным dev10 — 23 сентября 2026

На фиксированном локальном томе проверена цепочка retained preview → live
writer → загрузка изменённого источника в новую файловую базу → native
check/round-trip → CAS undo. Пять native шагов завершились с кодом 0;
бизнес-фазы на идентичных original/candidate inventory прошли, кроме
ожидаемого отказа при чужом UUID. Подробности и границы опыта — в
[отчёте](METADATA-LIVE-NATIVE-DEV10.md) и
[машинной квитанции](evidence/metadata-live-native-dev10-20260923.json).
