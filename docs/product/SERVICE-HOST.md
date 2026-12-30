# Native Observer service entrypoint and Git audit composition

## Git audit composition (schema 2)

`rentgen_core.service_composition.GitAuditWorker` connects the existing
`GitWatcherScheduler`, read-only `BslGitAnalyzer`, durable Observer findings,
`SchedulerJournal`, `NotificationOutbox` and owner-report builder/store through
the same `rentgen-service` console and native SCM entrypoint. It uses only built-in
components. Schema 1 source Observer configurations keep their existing behavior.

```json
{
  "schema": 2,
  "service_name": "Rentgen.GitAudit",
  "registry": "C:\\Rentgen\\registry.sqlite3",
  "profile": "C:\\Rentgen\\git-observer-profile",
  "project": "6e461c4d-e19c-4e37-85b3-3aa0961580b7",
  "diagnostics_root": "C:\\Rentgen\\diagnostics",
  "interval_seconds": 60,
  "max_cycles": 1,
  "mode": "dry-run"
}
```

Use the same `--console --config <absolute-local.json>` grammar. `mode` defaults
to `dry-run`: only strict configuration and existing local paths are validated;
no worker, Git/BSL process, journal, outbox or report is created. This is not a
runtime-readiness or authorization check. Explicit `mode: "read-only"` enables
the audit. These are the only accepted modes. `max_cycles` defaults to 1. An
integer from 1 to 10000 bounds the lifetime; explicit `null` runs until stop or
failure. Booleans, strings, floats and out-of-range integers are rejected.
`interval_seconds` is required and bounded to 5–86400. All other shown fields
are required; unknown fields, duplicate JSON keys, identity overrides, arbitrary
commands, scanner selection and notification URLs are rejected. Schema 2 uses
the same 16 KiB JSON, public metadata and canonical local path rules as schema 1.

`diagnostics_root` is an explicitly selected existing installation base. The
fixed installed BSL profile resolves under `<diagnostics_root>\Rentgen\runtimes`
and writes bounded scratch attempts under `Rentgen\diagnostic-runs`; the existing
adapter verifies its pinned runtime before execution. No download, source
capture/publish, source edit, Git fetch/checkout, model, runtime exporter or
notification sender is attached. Read-only refers to repository sources/refs:
the enabled audit writes local evidence and BSL scratch data.

The current Windows principal must already have project access and an existing
matching Observer profile. The worker acquires that profile's lease before
RUNNING and retains it until cleanup; an internal leased view lets GitWatcher
reuse that ownership without acquiring a nested lease. Scheduler journal and
outbox paths are fixed as `git-journal.json` and `git-outbox.json` in the profile.
Their initial canonical paths must stay at those exact locations. Existing
journal/outbox leaves, their `.lock`/`.tmp` siblings and the profile `worker.lock`
must be regular single-link files without symlink/reparse redirection. This
schema 2 startup check rejects static hardlink aliases before auxiliary lock
initialization; schema 1's path contract is unchanged. Profile,
state and scratch directories cannot overlap sources. This does not add an
OS sandbox or protection against later path replacement; existing deployment
ACL and filesystem-identity obligations still apply.

Each tick requires a previously published snapshot whose supported source
digest matches clean Git, then runs the existing watcher. Complete BSL evidence
and an owner report with matching commit and `git_source_verified` provenance
are mandatory before a success event is enqueued. Missing snapshot, incomplete
analysis or unavailable quality fails closed. This worker does not update a
stale snapshot; a separately authorized publisher must do that first. Runtime
business metrics remain `not_available`. Reports are saved in the existing
project state `owner-reports` store; each success outbox event includes its
`owner_report_id`. Unchanged commit/snapshot pairs reuse a receipt within one
lifetime; a new lifetime may create a new receipt.

One scheduler owns the finite cycle budget or explicitly continuous lifetime
and the existing restricted transient backoff. Its wait uses the service stop Event, so STOP/SHUTDOWN or a console
stop wakes interval/backoff waiting. An active tick finishes before cleanup;
there is no forced termination or wall-clock stop deadline. Journal, findings,
reports and outbox remain separate durable stores, not one transaction: later
failure may leave findings or a report without a success notification. Existing
bounded stores, full-queue failures and explicit interrupted-journal recovery
apply; no auto-ack, retention, restart or recovery is introduced.

If the scheduler returns with an unresolved final `error` event because the
cycle budget or stop prevented another retry, the worker raises that event's
CoreError code. The entrypoint reports `SERVICE_WORKER_FAILED` rather than a
successful stopped lifetime. A later successful cycle clears a prior transient
failure; stopping before the first tick or after success remains graceful.

`tests/unit/test_service_composition.py` checks strict/default config, actual
Git/Observer/store wiring with a typed fake BSL executor, fail-closed evidence,
output-path containment and cooperative stop; the same pipeline is exercised
through a mocked SCM lifecycle. No live SCM install/start/apply, service-account
acceptance or native BSL acceptance is implied.

## Явное разрешение для зарегистрированного Git-каталога

В конфигурациях schema 2 и schema 3 доступно необязательное поле
`"trust_registered_source": true`. При отсутствии поля или значении `false`
Рентген не добавляет исключение `safe.directory`; обычные настройки Git на
машине продолжают действовать. Допускается только JSON boolean: числа, строки,
`null`, массивы и объекты отклоняются. Schema 1 этого поля не принимает.
В `dry-run` даже значение `true` не создаёт worker и не запускает Git.

При `true` worker сначала проверяет существующие разрешения `project:read` и
`analysis:run`, привязку Observer к проекту, пользователю и источникам, а также
размещение рабочих каталогов. Затем он создаёт одно неизменяемое разрешение
для канонического каталога источников из регистрации проекта. Каталог доверия,
wildcard, произвольную команду или Git executable нельзя передать через JSON.
Перед каждым циклом обеих схем разрешения проекта проверяются до чтения Git.

Все чтения HEAD, ancestry, дерева, blob и повторные проверки snapshot используют
тот же объект разрешения. Только дочерний процесс Git получает
`-c safe.directory= -c safe.directory=<точный зарегистрированный каталог>`.
Пустое значение сбрасывает унаследованный список, а следующая запись разрешает
один каталог. Родительский, вложенный или другой репозиторий не получает этого
разрешения; несовпадение обнаруживается до запуска дочернего процесса.
Семантика описана в [документации Git](https://git-scm.com/docs/git-config/2.55.0#Documentation/git-config.txt-safedirectory).

Рентген не записывает исключение в global/system/repository config, не меняет
владельца, ACL, ref или index. Унаследованные переменные `GIT_*` удаляются без
учёта регистра; дочерний процесс получает фиксированные запреты prompt,
optional locks и lazy fetch, а также `GIT_NO_REPLACE_OBJECTS=1`. Поэтому чтение
конкретного коммита игнорирует replacement refs, сохраняя сами refs без изменений.
Значение этой переменной определено в [документации Git](https://git-scm.com/docs/git/2.55.0#Documentation/git.txt-GIT_NO_REPLACE_OBJECTS).

Это изменение входит в исходники опубликованной поставки из [READINESS](READINESS.md).
Локальные тесты используют настоящий Git и Go scanner, SQLite, отчёты и outbox;
результаты BSL внедряются тестовым адаптером. Фактический scope проверки
установленного stock worker под LocalService и его ограничения сохранены в
[qualification dev19](../../releases/core/0.1.0.dev19/qualification.json).
Локальные подставные результаты не заменяют installed/native-приёмку. Канонизация не
фиксирует filesystem identity и не
защищает от подмены каталога после проверки: требования к deployment ACL и
целостности executable остаются действующими.

### Ограничение вывода дочернего Git

Core ограничивает stdout во время чтения binary pipe:
HEAD/root/ref — 8192 байта, ancestry — 0 байт, tree listing — 4 MiB, один
blob — 1 MiB. Сохраняются пределы 256 BSL-файлов и 64 MiB суммарного содержимого.
Листинг может превысить предел и из-за файлов с неподдерживаемыми расширениями;
такой репозиторий получает явный отказ анализа.

Сохраняется максимум установленного предела плюс один байт для обнаружения
переполнения. stdin и stderr направляются в DEVNULL. Переполнение/тайм-аут
завершают принадлежащий вызову дочерний процесс, затем ожидается тот же handle
и закрывается stdout. Reader thread не создаётся. На Windows единственный
владелец pipe проверяет доступные байты через PeekNamedPipe, на POSIX читает
неблокирующий descriptor. Порядок poll/read сохраняет последние байты, даже
если процесс завершился сразу после пустого чтения.

Переполнение probe возвращает `GIT_PROBE_FAILED`, ancestry —
`GIT_ANCESTRY_FAILED`, analyzer — `GIT_ANALYZER_LIMIT`. Ошибки OS/тайм-аут
сохраняют прежние command-specific коды; отрицательный ancestry по-прежнему
возвращает `GIT_HISTORY_REWRITE`. Срок ожидания после spawn — 10 секунд.
Создание процесса и OS cleanup не образуют жёсткого срока STOP службы.
Эта граница проверяет завершение одного дочернего процесса; владение всем
деревом descendants и cleanup при аварии контроллера ею не подтверждаются.
Native SCM/BSL приёмка остаётся отдельным обязательным этапом.

## Continuous Git lifetime and journal compatibility

For schema 2 and schema 3, set both `"mode": "read-only"` and
`"max_cycles": null` to request continuous audit. Omitting `max_cycles` still
runs one cycle; omitting `mode` still performs an inert dry-run. One scheduler
retains the profile lease and run ID. Stop wakes an interval/backoff wait,
finishes an active tick and prevents a later tick. An unresolved retryable
failure on stop remains a service failure. This adds no automatic recovery or
restart after a fatal error.

The scheduler journal now reads two formats with the same fields:

| Journal schema | `cycle` and `failures` bounds | Writer behavior |
| --- | --- | --- |
| 1 | 0..10000 | Preserved while both counters fit |
| 2 | 0..9007199254740991 | Used when either counter exceeds 10000 |

Every write validates both counters before replacing the current file. The
second bound is the largest integer exactly represented by common JSON
clients. The 1 MiB journal limit, atomic replacement, run identity and explicit
interruption recovery remain. Recovery preserves a large counter; a new run
starts a new ID at zero and therefore writes schema 1 again.

Older Core versions cannot read schema 2. Stop the service and preserve its
journal before considering a downgrade; compatibility of a retained profile
must be reviewed separately. Do not delete or rewrite interrupted evidence to
force an older version to start.

Memory retains only the latest 1000 scheduler events. Schema 3 keeps unchanged
cycles out of the notification outbox; the existing 1000-entry outbox capacity
and explicit acknowledgement remain. Full storage/queues and authorization or
integrity failures stop the service. Continuous mode does not grant source
write permissions or call a model.

Local contracts include schema 2/3 stop during a tick and wait, error handling,
recovery across the journal boundary, and 10002 cycles with real journal persistence and
a controlled watcher. They do not constitute native Git/BSL acceptance under
LocalService, a long-running pilot, or general product readiness.

## Local BSL failure reason (since Core dev12)

When a bound BSL analysis fails, `profile/git-journal.json` can preserve its
validated reason in the fatal event:

```json
{
  "status": "fatal",
  "code": "GIT_ANALYZER_INCOMPLETE",
  "analysis_failure": {"schema": 1, "reason": "BSL_RUNTIME_MISMATCH"}
}
```

The journal's `run_id`, `cycle` and `updated_at` identify the run. Copy the journal
after a failure **before restarting**: a new run replaces this current-state
record. It is not an immutable failure archive.

Only known reasons from the fixed BSL runtime profile are recorded, after DTO
binding validation and a fresh authorization check. An invalid, unknown or
unavailable reason leaves `analysis_failure` absent; that absence does not mean
analysis succeeded. No source, paths, principal, stdout/stderr or exception text
is added. Access revocation takes precedence over analysis diagnostics.

The outbox retains its generic fatal `GIT_ANALYZER_INCOMPLETE` event and the
service CLI reports `SERVICE_WORKER_FAILED`. Transport error serialization is
unchanged. The optional journal field needs no state migration and does not
change retries, runtime integrity checks, cleanup or owner-report acceptance.
This diagnostics slice alone does not fix the intermittent cold-start failures
tracked in [issue #23](https://github.com/DmitrL-dev/1cai-public/issues/23).

## Autonomous snapshot preparation (schema 3)

Schema 3 opts into owned snapshot capture before the same bounded Git audit.
It accepts the schema 2 fields plus one required `scanner` field:

```json
{
  "schema": 3,
  "service_name": "Rentgen.GitAudit",
  "registry": "C:\\Rentgen\\registry.sqlite3",
  "profile": "C:\\Rentgen\\git-observer-profile",
  "project": "6e461c4d-e19c-4e37-85b3-3aa0961580b7",
  "diagnostics_root": "C:\\Rentgen\\diagnostics",
  "scanner": "C:\\Rentgen\\bsl-scan.exe",
  "interval_seconds": 60,
  "max_cycles": 100,
  "mode": "read-only"
}
```

The scanner must be an existing absolute local `.exe`; it is the trusted host's
Go scanner, with the same path checks and deployment integrity obligations as
schema 1. The worker constructs `RentgenGraphReaderFactory` and
`RentgenCapturedGoBuilder`. Mode still defaults to `dry-run`, cycles to 1, and
all schema 2 bounds apply. Dry-run does not construct or start the scanner.
Schema 2 behavior and the generic scheduler's defaults remain unchanged.

In current source, schema 1 and schema 3 declare their configured
`interval_seconds` to Observer. Its existing durable `polling` status records
gaps and clock regressions when an authorized capture/check cycle starts,
including after a worker restart. Schema 3 preserves this interval when
`trust_registered_source` selects the explicitly trusted Git observer.
Construction and status reads do not record a poll; schema 3 Git preflight
failures before capture do not advance the Observer check. Schema 2 has no
Observer capture cycle and retains its separate scheduler journal.
The status covers source checks. It does not establish SCM health, capture
success or the freshness of data in a live infobase. See [Observer polling semantics](OBSERVER.md#пропуски-опроса).

An embedding Python host can explicitly compose `GitAuditWorker.notification_host`
for this worker's outbox and fixed profile delivery journal. It schedules bounded
journaled batches, rechecks project authorization, and stops when the worker closes.
The caller supplies the trusted HTTPS adapter/secret and explicitly starts its
foreground `run()`. Service JSON and the normal console/SCM audit run do not enable
network delivery. See [notification host lifecycle](NOTIFICATION-DELIVERY.md#explicit-foreground-host-in-current-sources)
for retry, stop, restart, partial-batch semantics and remaining installed-delivery gates.

Under its existing lifetime lease, each tick authorizes `project:read` and
`analysis:run` before probing Git. It verifies the durable analysis profile/scope
and ancestry before snapshot writes, runs the existing Observer capture/report
step, then checks that the clean Git observation has not changed. Source edits,
administrative grants, profile initialization, model calls and native platform execution are
not part of this pipeline. `source:edit` is not required for owned capture.

The resulting snapshot must pass the existing Git/source verification.
`GitWatcher.tick(expected_observation=...)` checks the prepared observation
before either analysis or its unchanged fast path; its post-analysis and
pre-publication evidence checks still apply. A changed commit is rejected,
and a successfully captured snapshot may remain as local evidence. Missing or
failed evidence never becomes verified findings. Snapshot creation uses the
registered source layers unchanged: a `.` layer includes `.git` metadata, so
even an empty Git commit can change its source digest. This is the existing
bounded source association, not complete Git tree or temporal atomicity proof.

Schema 3 omits `unchanged` events from its outbox while retaining scheduler
cycle accounting. Analysis/error/fatal events and existing queue limits remain.
The generic `notify_unchanged` scheduler option defaults to `True`; schema 3
sets it to `False`. No notification is acknowledged or deleted automatically.

On restart, completed findings prevent repeated BSL analysis. The worker searches
the bounded existing owner store for a receipt matching the full newly verified
report except its generation timestamp, preserving the original receipt/date.
The existing capture/publication journal reconciles confirmed publication; no
new execution journal is introduced. A scheduler left `running` still requires
explicit `SchedulerJournal.recover(reason)`, and failed Observer jobs retain
their explicit retry requirement. Findings, owner receipts and outbox are
separate stores: interruption can still leave evidence without a success
notification, and this block does not add exactly-once delivery or live SCM
deployment acceptance.

Tests use real Git, the compiled Go scanner, confined capture/publication and
SQLite stores, with the existing typed fake BSL executor. They cover the first
and next commit, prepared-observation races, ancestry before capture,
authorization before/after capture, restart around publication and owner save,
receipt reuse, cooperative stop and over 1000 unchanged scheduler cycles.

После публикации Core dev11 [отдельный локальный сценарий](SERVICE-GIT-SCHEMA3-NATIVE-DEV11.md)
запустил **установленный** GitAuditWorker schema 3 с настоящим закреплённым
BSL-LS: новый чистый Git-коммит привёл к автономному snapshot и `analyzed`,
повторный цикл не добавил `unchanged` в outbox. Это console mode на одном
синтетическом модуле и уже использованном runtime. Первый цикл после свежей
установки runtime остаётся [неквалифицированным](https://github.com/DmitrL-dev/1cai-public/issues/23).

## Source Observer entrypoint

`rentgen_core.service_entry` supplies a stdlib/ctypes Windows SCM boundary and
the `rentgen-service` console command. The source Observer worker uses the
existing `LocalRuntime`, `RentgenGraphReaderFactory`, `RentgenCapturedGoBuilder`
and `Observer` composition. This is an adapter contract proof with mocked SCM,
not live service deployment or production acceptance. The source worker is
separate from the bounded `GitWatcherScheduler` host described below.

Use an existing protected configuration file with this exact JSON schema:

```json
{
  "schema": 1,
  "service_name": "Rentgen.Observer",
  "registry": "C:\\Rentgen\\registry.sqlite3",
  "profile": "C:\\Rentgen\\observer-profile",
  "project": "6e461c4d-e19c-4e37-85b3-3aa0961580b7",
  "scanner": "C:\\Rentgen\\scanner.exe",
  "interval_seconds": 60,
  "max_cycles": 1
}
```

All fields except `max_cycles` are required. `max_cycles` is either an integer
from 1 to 10000, or `null`/absent to run until STOP, SHUTDOWN or failure. An
integer budget terminates the lifetime once; there is no automatic restart.
`interval_seconds` is an integer from 5 to 86400. Booleans and floating point
numbers do not satisfy either integer contract. For a bounded console smoke
test, retain `max_cycles: 1` and run:

```powershell
python -m rentgen_core.service_entry --console --config C:\Rentgen\settings.json
```

This performs an authorized Observer tick and can capture/publish local state;
it is not a dry run. The existing Observer profile must already belong to the
current Windows process principal and project. The adapter never initializes
or rebinds a profile, changes membership, selects an identity from JSON or
invokes `Observer.retry()`. `Observer.locked()` validates project permissions
and profile binding and holds the lease for the entire worker lifetime; `_tick`
is the explicit internal adapter used while that lease is held, as in the
existing Observer CLI. `close()` releases that lease. The runtime's other
resources remain scoped to its existing operations.

The registry is an existing regular local file, not a JSON configuration. The
profile is an existing directory; the scanner is an existing `.exe` file.
The configuration itself is an existing `.json` file. Every path is absolute,
at most 240 characters, and checked again after canonical resolution. UNC and
device paths, mapped remote/unknown drives on Windows, traversal, alternate
streams, reserved Windows names, control/surrogate characters, `%` expansion
and credential-like names are rejected. Canonicalization follows links;
hardlinks are accepted. These checks do not establish ACLs, executable trust,
file identity or protection against replacement between validation and use.

Config reads retain at most 16 KiB plus one overflow byte. Invalid UTF-8, BOM,
duplicate JSON fields, nonfinite numbers, unknown/missing fields and invalid
canonical project UUIDs fail closed. No configuration field loads a module,
executes a shell command, supplies an environment or carries credentials.
Names and paths are public metadata; arbitrary opaque secrets disguised as
names cannot be detected. Keep credentials out of configuration and argv.

Only `--console --config <path>` or `--service --config <path>` is accepted;
duplicate/extra arguments and abbreviations are rejected without echoing input.
Console mode emits one small JSON outcome with a completed cycle count, or a
fixed generic error code, and returns 0 or 2. It does not print Observer events
or raw exception text. Ctrl+C in console mode releases owned resources. A
trusted embedding can pass `worker_factory(config)` and a console `stop_event`
directly in Python. The returned worker must implement `tick()` and `close()`;
the factory owns cleanup if construction fails before it returns a worker.
The entrypoint calls a returned worker's cleanup once, including after failure.

## SCM lifetime and deployment boundary

Service mode checks the Windows platform before loading config or runtime, then
connects the process's main thread with `StartServiceCtrlDispatcherW`. The
own-process dispatch table's name is ignored by Windows; the actual service
name from `ServiceMain`'s first argument is registered and checked against
`config.service_name`. Extra SCM start arguments are rejected, never interpreted
as config overrides. See Microsoft's
[dispatcher contract](https://learn.microsoft.com/en-us/windows/win32/api/winsvc/nf-winsvc-startservicectrldispatcherw).

`ServiceMain` immediately calls `RegisterServiceCtrlHandlerExW` and reports
`START_PENDING` with no accepted controls. One worker thread then loads config,
authenticates and acquires the Observer lease. A ready handshake allows
`RUNNING` only after startup succeeds. The service accepts STOP and SHUTDOWN;
`HandlerEx` only signals events and returns, without worker joins or I/O.
INTERROGATE returns success without publishing another status; unsupported
controls return `ERROR_CALL_NOT_IMPLEMENTED`. These follow Microsoft's
[control handler contract](https://learn.microsoft.com/en-us/windows/win32/api/winsvc/nc-winsvc-lphandler_function_ex).

The ServiceMain coordinator owns every status write. On a stop request or
worker completion/failure it reports `STOP_PENDING`, disables accepted controls,
allows cleanup and joins the worker, then attempts exactly one `STOPPED` report.
There are no later status writes. Stop observed before the RUNNING decision
skips RUNNING. An already in-flight RUNNING report can race with a new stop
request and is followed by STOP_PENDING; Event/WinAPI are not an atomic pair.
SCM API failures stop the worker cooperatively and make the overall result a
failure; registration failure has no handle with which to report STOPPED.

All worker exceptions are fatal in service mode. There is no retry/backoff
policy or automatic recovery in this source worker. Cleanup failure also fails
the lifetime, and a simultaneous stop cannot erase a failure. SCM receives only
fixed numeric failure statuses (`ERROR_SERVICE_SPECIFIC_ERROR` / 1066, with
service-specific 1=config, 2=worker, 3=SCM); service mode emits no console output.
Raw exceptions, tracebacks, notes and event payloads are not copied into public
outcomes. The existing Observer persistence retains its own evidence rules.

Interval waits are interruptible. An active factory, tick or cleanup must return
on its own; this adapter does not forcibly terminate a thread/process or promise
a wall-clock stop deadline. Pending statuses use a 30-second initial wait hint
and one checkpoint, with no timer pretending that a hung operation is making
progress. Shutdown can outlast Windows's deadline. Hard termination cannot
guarantee cleanup or a final SCM status; interrupted Observer jobs require the
existing explicit recovery workflow. See Microsoft's
[status reporting requirements](https://learn.microsoft.com/en-us/windows/win32/api/winsvc/nf-winsvc-setservicestatus).

**The installed `rentgen-service.exe` console-script launcher is not proven as
an SCM service image.** A pip launcher can create a child Python process while
SCM owns the launcher process. The dispatcher must run in the actual service
process. `ServiceInstallSpec` rejects the known `rentgen-service.exe` basename
case-insensitively in either the supplied path or its canonical target with
`SERVICE_IMAGE_UNSUPPORTED`, before any SCM command. Install/update repeat this
validation before their first SCM query. The error contains no path or argv.
This guard does not identify every launcher or certify a renamed binary; the
native EXE contract still requires independent same-process deployment evidence.
The installer supports a fixed direct-interpreter ImagePath using
`python.exe`/`pythonw.exe` with exactly
`-I -m rentgen_core.service_entry --service --config <path>`, alongside its native
EXE grammar. The package must be installed in that interpreter's site-packages;
`-I` excludes working-directory and user-site imports. The executable basename
does not prove interpreter integrity or same-process behavior, and this change
does not build a native launcher or perform live SCM acceptance. See
[SERVICE-INSTALLER.md](SERVICE-INSTALLER.md) for validation and deployment bounds.

The installer defaults to `NT AUTHORITY\LocalService`. That principal's project
membership and exact Observer profile binding must be provisioned separately;
a profile initialized by an interactive user is not automatically usable.
Account ACLs, signing, packaging, reboot/start/stop/recovery behavior and live
SCM acceptance remain unverified. Tests exercise config, source adapter lease
ownership, foreground budgets, mocked native ABI calls, startup/control races,
failure statuses and cleanup; no live SCM install/start was performed.

## Bounded Git scheduler host

`rentgen_core.service_host.WindowsServiceHost` adds a foreground lifetime to an
already configured `GitWatcherScheduler`. It is an integration boundary for a
caller-owned Windows service adapter. It does not register with the Windows
Service Control Manager, install a service, create a worker thread, configure
accounts or recovery actions, or provide a service executable or CLI command.

```python
from rentgen_core.git_watcher import GitWatcherScheduler
from rentgen_core.service_host import WindowsServiceHost

# watcher already contains the authorized Observer and analyzer callback.
scheduler = GitWatcherScheduler(watcher, interval=60, journal=journal)
host = WindowsServiceHost(scheduler, max_cycles=100, cleanup=close_owned_resources)
# The embedding application's stop/cancel callback calls host.stop().
events = host.run()
```

The host runs synchronously once. `max_cycles` is an integer from 1 to 10000
(default 100); a smaller scheduler limit is retained. The host never starts a
second scheduler run when this budget is exhausted. Events retain the scheduler's
existing bound of the most recent 1000 cycles. No wall-clock deadline is promised:
the caller's analyzer, journal I/O and cleanup must each finish on their own.

`stop()` and `cancel()` are equivalent idempotent, thread-safe requests. They may
be called before `run()`, during a tick or during interval/backoff waiting. A
request wakes the host's wait and prevents a later tick; an active tick is allowed
to finish with its existing observer lock and persistence rules. A stop racing
with the start of a tick may allow that tick to finish. The host neither kills
processes nor cancels an analyzer internally. The original scheduler stop
predicate is also checked between ticks, but changing that predicate does not
wake an active wait: a service control callback should call `host.stop()`.

The host copies scheduler configuration and owns the wait/stop callbacks for
that run. It leaves the supplied scheduler unchanged, preserving its watcher,
interval, backoff cap, journal and optional local outbox. Its custom `sleep`
callback is replaced by an interruptible `threading.Event.wait`. The caller must
not run the supplied scheduler or reuse its journal concurrently. A second or
concurrent `host.run()` fails with `SERVICE_HOST_ALREADY_RUN`; create a new host
only after explicitly deciding to start another bounded run.

Host retries are restricted to `GIT_PROBE_FAILED`, `GIT_ANCESTRY_FAILED`,
`GIT_HEAD_CHANGED` and `GIT_TRACKED_DIRTY`, using the scheduler's capped
exponential backoff. A successful cycle resets backoff. If the supplied scheduler
has an explicit `retry_codes` set, the host uses its intersection with this list;
an empty set allows no retries. All other `CoreError` codes, including unknown
ones, are fatal and propagate. Existing scheduler fatal codes cannot be made
retryable. Each allowed failure remains visible as an error event and consumes
one cycle. Calling `GitWatcherScheduler` directly without `retry_codes` retains
its existing error policy.

An optional `cleanup` callback runs exactly once after the accepted run, on
completion, cancellation or failure. The caller defines which resources it
owns; the host does not guess `close()` methods on the watcher or observer.
Cleanup errors propagate after a successful run. If a run has already failed,
the original exception is retained and a cleanup failure is attached as a
Python exception note. Secondary failures while recording a scheduler failure
or closing its journal are likewise attached to the primary exception; a failed
diagnostic write cannot guarantee a durable fatal event. A process termination
cannot guarantee cleanup: the
existing scheduler journal requires explicit operator recovery for a leftover
`running` record. No automatic recovery or restart is performed.

The host does not start the native platform or deliver external notifications. Analyzers
are supplied by the caller and retain their own effects and timeout obligations.
The optional outbox remains a local queue; the host neither sends nor acknowledges
its events. With no outbox configured, the host creates no notification channel.

`tests/unit/test_service_host.py` covers finite budgets, stop before/during a tick,
waking backoff from another thread, capped/reset backoff, cleanup, fatal error
identity, explicit retry restrictions and unchanged scheduler configuration.
These are library contract tests; they do not constitute SCM installation,
service account, reboot, recovery-policy or native platform acceptance evidence.
