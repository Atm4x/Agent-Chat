# Agent Chat — External Agent Control Plane

**Версия:** 1.0 / 2026-12-08\
**Статус:** проект спецификации, не результат аудита текущей кодовой базы.\
**Связанный документ:** `MCP_STEERING_SPEC.md` v1.0. Этот документ дополняет его; уточнения модели наблюдаемости, допуска к мутациям и ограничений облачного harness имеют приоритет при конфликте. Исходный документ и код приложения не изменяются.

## 1. Исходные условия и граница ответственности

Agent Chat управляет облачным агентом, не контролируя его inference loop. Агент обращается к компьютеру пользователя через прокси инструментов и публикует сообщения добровольными вызовами инструментов, описанными в системных инструкциях агента. Не предполагаются API чтения reasoning, контекстного окна, токенов, стоимости, внутренних response/turn, принудительного пробуждения или остановки генерации. Не предполагается, что все действия облачного агента проходят через Agent Chat: гарантии относятся только к контролируемым ресурсам.

Это не замена Codex/Claude Code/Freehand. Это внешний control plane, управляющий локальными ресурсами и коммуникацией, с облачным агентом как внешним участником. Runtime должен быть богат возможностями, model-facing интерфейс — компактным и стабильным.

### 1.1. Источники истины

| Сущность | Авторитетный источник |
|---|---|
| Сообщение пользователя, подтверждение, отмена | Локальный сервер, аутентифицированное действие GUI |
| Вызов прокси-инструмента и его результат | Dispatcher и исполнитель |
| Процесс, PID, exit code, stdout/stderr | Worker компьютера пользователя |
| Локальное изменение файла | Управляемая операция, FS observation, snapshot |
| Публичное сообщение агента | Явный вызов `send_message` или существующий эквивалент |
| Внутреннее состояние модели, reasoning, токены | Неизвестно; только если в будущем появится авторитетный API |
| Сообщение фактически понято моделью | Недоказуемо; ACK означает заявленную обработку на уровне протокола |

Не реконструировать внутренние события по эвристикам. Отсутствие вызовов MCP не доказывает thinking, idle, completion, зависание или отключение агента. Соединение MCP может быть краткоживущим; открытый транспорт не доказывает, что inference активен.

## 2. Матрица применимости заимствований

| Идея | Решение | Обоснование и адаптация |
|---|---|---|
| Codex/Claude Code lifecycle hooks | P0, адаптировать | Только события прокси, worker и GUI; не `PreModelRequest` или настоящий `Stop`. |
| Codex event-driven UI | P0, адаптировать | Журнал наблюдаемой активности, не скрытый transcript. |
| Claude Code Channels | Optional | Нативный push только при подтвержденной поддержке принимающим harness; иначе inbox. |
| MCP steering, mutation barrier | P0, оставить | Доставка на границах вызовов, принудительное ограничение локальных эффектов. |
| Claude Code permission hooks/elicitation | P0, адаптировать | Собственный approval store и GUI; MCP elicitation только после negotiation и при реально доступном UI. |
| Codex apply_patch | P0, оставить | Исполнение freeform-патча на ПК, независимо от формата внутренних вызовов облачной модели. |
| Codex Code Mode | P1, условно | Опциональный ограниченный orchestration tool, не подмена внутреннего Code Mode модели. |
| Codex/Claude Code persistent processes/tasks | P1, оставить | Серверные jobs и потоковый вывод; никакого обязательного push в модель. |
| Freehand output spilling | P1, оставить | Полные результаты в artifact store; малый preview и произвольное чтение. |
| Freehand meter | P1, урезать | Локальные метрики и wall clock с известной точкой отсчета. Токены/стоимость/время reasoning неизвестны. |
| Claude Code / Freehand checkpoints | P1, адаптировать | Откат управляемых локальных изменений, не скрытой истории агента. |
| Lazy Tool Discovery | P2, условно | Локальный каталог и typed dispatch возможны; native deferred schemas зависят от harness. |
| Persistent Goals / task list | P1, адаптировать | Цели на сервере и явные progress reports; автопродолжение модели не обещается. |
| Freehand self-managed context | Не переносить | Отсутствует право редактировать настоящий model context. Возможен отдельный external working memory. |
| Rewind/Fork conversation | Не переносить как native | Можно ветвить локальный журнал/проект; нельзя откатить или клонировать скрытый контекст. |
| Claude Code subagent delegation | Условно | Локальная маршрутизация нескольких уже предоставленных агентов; создание облачного агента зависит от хоста. |
| Native stop/interrupt/steer | Не обещать | Локальный stop означает запрет операций; не отмена cloud inference. |

## 3. Архитектурное ядро

```mermaid
flowchart TD
  U[GUI / User] --> C[Control Plane]
  C --> I[Inbox and approvals]
  C --> J[Event Journal]
  A[Opaque cloud agent] --> D[Authenticated MCP Dispatcher]
  D --> H[Tool lifecycle pipeline]
  I --> H
  H --> W[Local worker / capability executor]
  W --> T[Process / File / Artifact stores]
  T --> J
  H --> J
  H --> R[Result envelope / Inbox delivery]
  I --> R
  R --> A
  J --> U
```

Control Plane хранит состояние, Worker исполняет эффекты, Dispatcher является единственной точкой допуска. GUI подписывается на журнал; не используется как источник разрешения на исполнение без аутентифицированной записи на сервере. Никакая блокировка не должна зависеть от наличия GUI-соединения.

Не связывать InboxStore с конкретными file/shell handlers. Для вложенных операций Code Mode используется тот же dispatcher и та же policy. Журнал и artifact store должны быть независимы от транспортной сессии MCP.

## 4. Что именно означает lifecycle / state machine

**Да: минимальное ядро — state machine каждого вызова инструмента. Но inbox — отдельный автомат, общий для всех вызовов агента.** Дополнительно необходимы независимые автоматы approval и job, поскольку они могут жить дольше RPC. Не строить автомат скрытых стадий reasoning.

### 4.1. Tool invocation state machine

```mermaid
stateDiagram-v2
  [*] --> Received
  Received --> Validating
  Validating --> Rejected: invalid / unauthorized
  Validating --> Admission: valid
  Admission --> Blocked: pending inbox / policy / approval
  Admission --> Admitted: allowed
  Admitted --> Running
  Running --> Succeeded
  Running --> Failed
  Running --> Cancelled: confirmed stopped
  Running --> OutcomeUnknown: worker lost
  Succeeded --> Finalized
  Failed --> Finalized
  Cancelled --> Finalized
  OutcomeUnknown --> Finalized
  Blocked --> Finalized
  Rejected --> Finalized
  Finalized --> [*]
```

`Finalized` означает сохранение результата попытки и формирование ответа; отдельно фиксируется состояние транспорта: `response_prepared`, `response_sent` (если реально наблюдается), `delivery_unknown`. Ни одно из них не является подтверждением чтения моделью. `Blocked` означает, что операция не была передана исполнителю. `Cancelled` не означает, что уже произведенные эффекты откатились. `OutcomeUnknown` запрещает слепой повтор потенциально неидемпотентной операции.

Hooks — не произвольные shell-скрипты, а точки расширения внутри этого автомата:

| Hook | Контракт |
|---|---|
| `OnToolReceived` | Идентификация, логирование, дедупликация |
| `ValidateTool` | Схема, auth, канонические пути/ресурсы |
| `BeforeAdmission` | Классификация эффектов, preconditions, approvals, inbox gate |
| `OnToolAdmitted` | Фиксация operation id, ревизии и разрешения |
| `OnToolStarted` | Подтвержденное начало worker execution |
| `OnToolProgress` | Наблюдаемый вывод, artifacts, progress |
| `AfterToolSettled` | Точный outcome, эффекты, журнал |
| `BeforeToolResponse` | Свежее состояние inbox и минимальный footer |
| `OnTransportLost` | Обновление наблюдаемости, не фиктивный stop агента |

`OnUserMessage`, `OnApprovalResolved`, `OnJobSettled` — отдельные серверные события. `PreModelRequest`, `PostReasoning`, `PreCompact`, `TurnCompleted` и `Stop` отсутствуют без соответствующего API хоста. Расширения не могут обходить admission; audit failure для мутаций обрабатывается fail-closed, а сбой необязательной метрики не должен скрывать реальный результат.

### 4.2. Inbox state machine (независимая от инструмента)

Область `scope = (session_id, agent_id)`; права на workspace дополнительно проверяются отдельно. Новое сообщение имеет durable message id и монотонную revision. `pending` — вычисляемое свойство: `acknowledged_revision < inbox_revision`.

```mermaid
stateDiagram-v2
  [*] --> Clean
  Clean --> Pending: user message committed
  Pending --> Pending: further messages
  Pending --> Offered: full payload included in response
  Offered --> Pending: more messages / partial delivery
  Offered --> Clean: contiguous ACK to latest revision
  Offered --> Offered: retry / repeat delivery
  Clean --> Clean: duplicate ACK
```

Диаграмма — упрощенная визуализация, реализация хранит cursors, а не взаимоисключающие enum-состояния для всей очереди. `notification` не переводит текст сообщения в `Offered`: доставлен только сигнал. `inline` предлагает сами сообщения. `read_inbox` доступен в обоих режимах, non-destructive, cursor-based. ACK не доказывает понимание, но создает проверяемую синхронизационную границу.

Нельзя иметь независимые inbox на каждый handler. Иначе параллельный write обойдет уведомление, сформированное read-инструментом.

### 4.3. Наблюдаемое состояние GUI

Показывать независимые измерения, а не один выдуманный статус модели:

- Last contact: время последнего достоверного агентского события.
- Active operations: число известных running/admitted операций, список jobs.
- Inbox: pending / offered / acknowledged по курсорам.
- Approvals: открытые запросы.
- Reported activity: последнее добровольное сообщение агента с timestamp.
- Access: enabled / paused / revoked для локальных ресурсов.

При отсутствии операций: «Нет наблюдаемой активности · последний контакт N секунд назад». Не писать «Thinking N секунд» или «Agent idle». `read_inbox(wait_ms > 0)` означает наблюдаемое ожидание внутри конкретного RPC, но параллельные действия агента могут существовать. `report_done` — сообщение агента о завершении задачи, а не доказательство завершения cloud turn.

## 5. Steering: уточненный контракт

Сохраняются оба режима из `MCP_STEERING_SPEC.md`:

- `inline`: результат инструмента + фактические сообщения пользователя;
- `notification`: результат инструмента + сигнал `INBOX_PENDING`, затем агент вызывает `read_inbox`.

Для блокируемой мутации результат сообщает `STEERING_REQUIRED`, `executed: false`, `side_effects: false` только при фактическом отказе до передачи worker. Для уже работающей мутации эти значения использовать нельзя. Данные steering берутся из доверенного InboxStore, а не из stdout или содержимого прочитанного файла.

```json
{
  "operation_id": "op_8",
  "status": "blocked",
  "code": "STEERING_REQUIRED",
  "executed": false,
  "steering": {
    "mode": "notification",
    "inbox_revision": 42,
    "acknowledged_revision": 41,
    "pending_count": 1,
    "next_action": "read_inbox"
  }
}
```

Критический сигнал дублируется в model-visible MCP text content; не полагаться на скрытые `_meta`, клиентский UI или сохранение `structuredContent` хостом. Не выдавать tool payload за `role=user`, system message или нативный steering. По мере возможности сохранять исходные типы MCP content и исходный результат инструмента.

### 5.1. Gate и гонки

`admit_mutation` линеаризуется относительно `append_user_message` и изменения permission epoch на одном авторитетном координаторе; необходимо сохранить operation id и admission revision. Не удерживать mutex на время команды или long poll. Admission — точка начала ответственности, а не гарантия остановки уже принятого эффекта. Между admission и worker start worker проверяет действительность допуска; отмененные/истекшие/повторно использованные допуски отклоняются. Если требуется строгая гарантия «ни одного эффекта после приема сообщения», исполнение должно поддерживать транзакционный commit/fencing на контролируемом ресурсе; произвольная shell-команда такую гарантию не дает.

Read-only выполняется штатно; snapshot inbox берется в момент формирования ответа после завершения чтения. Если новое сообщение пришло после snapshot, оно будет доступно при следующем `read_inbox`/tool call, а следующие мутации уже блокируются. Раздельные scope не должны позволять обойти workspace-level revocation. Все потенциальные мутации, включая вложенные, проходят gate. Произвольный shell, GUI input, process stdin и сетевые write операции по умолчанию потенциально изменяющие. Отдельно гарантировать локальную policy для stop/kill как user-authorized control-plane операции.

### 5.2. Самостоятельная проверка `read_inbox`

Контракт: `read_inbox(after_revision?, limit?, wait_ms=0) -> messages, inbox_revision, offered_through, has_more, pending_approvals`.

- Вызов в начале задачи; между логическими этапами reasoning, когда агент сам решает сделать tool call; перед изменением стратегии; после уведомления; перед публичным финальным отчетом.
- При отсутствии полезной работы и явном ожидании пользователя допускается bounded long poll: сервер ждет событие, не вызывает модель повторно. Максимум ожидания определяется реально работающим transport timeout, а не предположением. Подписка + повторная проверка cursor защищают от lost wakeup.
- Таймаут не равен завершению задачи и не должен автоматически вызывать бесконечный polling. Агент возвращает управление хосту или ожидает повторно только при явной политике сессии.
- Отдельный `ack_inbox(through_revision)` либо ACK, явно переданный с очередной управляемой операцией (если контракт предыдущей спецификации реализован). Сервер проверяет, что весь непрерывный диапазон был предложен агенту. Параллельное поступление новой ревизии оставляет gate закрытым.
- Ни прокси, ни MCP tool не могут самостоятельно запустить вызов во время чистого reasoning или принудительно разбудить уже завершившийся облачный turn.

## 6. Approval Store — согласования независимо от чата

Claude Code permission hooks и MCP elicitation показывают полезную границу между запросом, решением пользователя и продолжением операции. Для Agent Chat реализовать собственный механизм, не полагаясь на доступ к UI облачного хоста.

`request_approval(question, options, intent_scope?, proposed_operation?)` создает durable request. Может вернуть немедленно `request_id`; агент продолжает независимое исследование или использует `read_inbox(wait_ms=...)`. GUI показывает карточку с понятным вопросом, параметрами, вариантом отказа. Ответ пользователя сохраняется атомарно вместе с записью inbox.

Состояния: `pending -> approved | denied | cancelled | expired`; терминальные записи не перезаписываются. Для изменения решения создать новый request или явно отозвать действующее разрешение; повысить permission epoch. Различать архитектурный выбор (например A/B) и исполнимое разрешение на конкретную мутацию. Разрешение привязывается к principal, workspace, canonical operation/args hash, ограничениям, сроку и допустимому числу использований. При изменении патча/аргументов требуется новый допуск. ACK inbox не равен approval. Текст «да» сам по себе не является authorization token; GUI должен связать ответ с конкретным запросом.

При отсутствии решения read-only не блокировать глобально; зависимую мутацию не исполнять. Отказ не превращается в запрос на повторную авторизацию без изменения задачи. Не выполнять отложенную мутацию автоматически при ответе: агент читает решение и заново вызывает инструмент с учетом текущего контекста.

## 7. Event Journal и публичные сообщения агента

Append-only журнал собственных событий. Пример типов:

```
UserMessageQueued, InboxPayloadOffered, InboxAcknowledged,
ApprovalRequested, ApprovalResolved, PermissionRevoked,
ToolReceived, ToolAdmitted, ToolBlocked, ToolStarted, ToolSettled,
ProcessOutputAvailable, JobStarted, JobSettled,
FileChangeObserved, PatchApplied, ArtifactStored,
AgentMessagePublished, AgentProgressReported, AgentCompletionReported,
ConnectionObserved, WorkerDisconnected, OutcomeReconciled
```

Envelope: `event_id`, durable monotonic `seq`, UTC timestamp, session/agent/workspace IDs, `operation_id`/`job_id`/`message_id`, event type, schema version, producer, payload/reference. Не хранить секреты и сырые stdout в общем журнале по умолчанию. Большие данные в ACL-controlled artifact store; event содержит ссылку. На reconnect GUI читает после последнего `seq`; snapshot + replay; dedup по event id. При crash между side effect и записью outcome — reconciliation, не exactly-once обещание.

`send_message(text, kind, message_id?)` — явная публикация агента, GUI отображает ее как публичное сообщение, а не reasoning. `report_progress(goal_id, summary, next_step?, status?)` — необязательный структурированный self-report; помечать как reported, не verified. `report_done` может быть объединен с `report_progress(status=completed)`. Не заставлять агента пересказывать каждую мысль, писать heartbeat каждые N секунд или дублировать естественный ответ. Если у существующего приложения уже есть эквивалент — расширить контракт, не плодить дубликаты.

## 8. Persistent Process / Job Runtime

Перенести идею `exec_command`/`write_stdin` из Codex и background tasks из Claude Code в локальный worker. Длительная операция возвращает handle быстро, а не блокирует внешний агент до окончания.

| Операция | Назначение |
|---|---|
| `exec` | Запуск с ограниченным временем первичного ожидания; exit result или job handle |
| `job_status` | Состояние, elapsed, exit status, доступные результаты |
| `job_read` | stdout/stderr по byte cursor, limit, optional wait |
| `job_write` | stdin; потенциальная мутация, проверка policy |
| `job_cancel` | Запрос остановки с последующей проверкой реального outcome |
| `job_list` | Активные/недавние локальные jobs в разрешенном scope |

Job состояния: queued, running, cancellation_requested, succeeded, failed, cancelled, outcome_unknown. Job принадлежит worker/session, а не открытому RPC. PID недостаточен для идентификации: внутренний id и process start identity. При reconnect worker reconciles actual state; если невозможно установить outcome, не выдавать выдуманный exit code. GUI получает streaming независимо от агентских запросов; агент получает результаты при следующем обращении или через явное чтение. Уведомление о завершении job может входить в компактный служебный footer; не путать его с пользовательским steering и не блокировать мутации из-за обычного job notification.

Существующий процесс с побочными эффектами не становится безопасным от появления inbox. Для управляемых транзакций — проверка перед commit. Для произвольного процесса — запрет новых операций, optional cancel по явно заданной политике, отчет о возможных частичных эффектах. Не разрешать старому запущенному процессу порождать неконтролируемые обходные записи в защищенный workspace; строгая изоляция требует sandbox/worker enforcement.

Если host поддерживает стандартизованное MCP tasks/elicitation — отдельный adapter после проверки capabilities. Базовый путь — обычный tools/call + handle, без предположения о поддержке host-side backgrounding.

## 9. Artifacts и минимальные tool outputs

Freehand выносит длинные результаты из активного transcript; Agent Chat может перенять это на собственной границе без изменения скрытого контекста модели. `ArtifactStore` сохраняет полные логи, диффы, результаты поиска и метаданные с устойчивым id, размером, MIME, hash, ACL и retention. Ограниченный preview должен явно помечаться как неполный; не подменять отсутствие ошибок успешным статусом.

`artifact_read(id, offset, limit)`, `artifact_search(id, pattern, cursor, limit)`; результаты доступны только в разрешенном scope. Для бинарных данных — отдельный формат/ссылка, не сериализовать огромные массивы в JSON. Сохранять важные exit codes, диагностические блоки и summary только если надежно получены. Не пересказывать произвольный лог как факт без валидации. Полный вывод не должен автоматически повторно попадать в каждую следующую модельную операцию. Не обещать, что host не обрежет сам MCP response; держать steering сигнал коротким и model-visible.

## 10. Observable Runtime Meter

Можно измерять локально:

- время с момента создания локальной задачи/последнего пользовательского сообщения/последнего агентского контакта;
- latency proxy RPC и отдельно execution latency worker;
- активные jobs, их длительность, exit codes;
- количество наблюдаемых вызовов, входящих сообщений, approvals, управляемых изменений;
- размер MCP payload в байтах, объем локальных логов и artifacts;
- wall-clock deadline, если задан пользователем, и остаток до него.

Не измеряем: фактические токены, цену inference, размер model context, cache hit rate модели, время reasoning, весь облачный wall-clock за пределами наблюдаемой задачи. Отсутствующие значения — null/unknown, не ноль и не оценка под видом факта. Интервал между вызовами содержит неизвестную смесь inference, сети, хостового scheduling и инструментов вне прокси.

Если нужен footer для агента, передавать компактно и по делу: `deadline_remaining_ms`, `pending_inbox`, `settled_jobs`. Полная статистика доступна по запросу и в GUI. Не добавлять каждую метрику к каждому ответу. Deadline может ограничить локальные допуски только при явной политике; не обещает остановку модели. Все timestamps UTC; длительности по monotonic clock внутри worker.

## 11. Checkpoints, diff, undo

Claude Code отслеживает изменения через file-edit tools; shell-only изменения могут не попасть в rewind. У Agent Chat аналогичное ограничение, пока произвольный worker не изолирован и не ведет надежный журнал эффектов.

Для `apply_patch`, `write`, `rename`, `delete` сохранять preimage и postimage hashes, путь, operation id, ownership metadata, checkpoint id. Snapshot before first mutation; atomic write/transaction где реально поддерживается. UI diff формируется из подтвержденных изменений, а не текста, заявленного моделью. Rollback — отдельная авторизованная операция, проверяющая текущий hash против ожидаемого postimage; при конфликте с пользовательским изменением вернуть conflict, не затирать файл. Rename/delete имеют явные обратные действия, symlink/path policy обязательна.

Для shell-команд: маркировать coverage `managed`, `observed_unattributed`, `unknown`. FS watcher показывает наблюдаемое изменение, не обязательно автора. Полноценный rollback произвольного shell возможен лишь с согласованным snapshot/overlay или другой инфраструктурой изоляции. Git не заменяет авторизацию, нельзя использовать разрушительный reset как универсальный undo. Внешние эффекты (push, API, БД) не считаются автоматически обратимыми.

Можно восстановить локальный workspace и ветвить локальный Event Journal. Нельзя обещать rewind/fork скрытой памяти облачного агента. После rollback доставить новое inbox-сообщение с изменением workspace revision; оно блокирует дальнейшие stale мутации до обработки.

## 12. Editing / Code Mode / Tool Discovery

Сохраняется раздел редактирования из `MCP_STEERING_SPEC.md`. Freeform `apply_patch` и Code Mode — разные уровни: patch — формат редактирования, Code Mode — orchestration вызовов. У локального прокси собственный MCP tool `apply_patch(patch: string, ...)`, передающий Codex-подобный сырой payload. Это не нативный freeform tool API принимающего облачного harness. Если используется original Rust parser, проверить лицензию, актуальный интерфейс и тесты; не обещать полную совместимость самописного парсера без differential tests.

Пример payload:

```diff
*** Begin Patch
*** Update File: src/main.rs
@@
-    let timeout = 100;
+    let timeout = 500;
*** End Patch
```

Опциональный `code_mode` — sandboxed orchestration ограниченного набора capability calls. Каждый вложенный вызов, включая операции в цикле и parallel batch, идет через тот же Dispatcher. Не выдавать программе прямой необмеженный filesystem/network access в обход gate. Если batch встретил steering block, не выполнять зависимые write steps, возвратить частичные результаты и свежий steering; batch не атомарен, если транзакция не заявлена отдельно. Не обещать, что облачная модель увидит результат в середине одного непрерывного JS-вызова; для этого нужен return boundary или поддержка хоста.

Lazy discovery: если каталог велик, компактные `tool_search`/`tool_describe` могут выдавать только необходимую информацию, а `invoke`/Code Mode — валидировать параметры в локальном registry. Это дополнительный model-facing API, не фактическое удаление уже загруженных схем из контекста хоста. Основные control tools (`read_inbox`, ACK, approval, message publication) всегда доступны по стабильным именам; не прятать их за discovery. Нативное MCP tools/list_changed или host tool-search не считать гарантированным обновлением model-visible каталога. Не усложнять небольшую систему каталогом до реальной необходимости.

## 13. Goals и внешняя рабочая память

`GoalStore`: goal id, исходная задача, критерии принятия, user constraints, status, deadline, ссылки на evidence. Статус может меняться пользователем или явным агентским report; автоматическая верификация только по известным проверяемым критериям. Смена/отмена цели создает inbox revision. Сохранение цели не означает продолжение инференса после turn.

Freehand self-managed context не воспроизводим без доступа к настоящим запросам модели. Вместо него разрешается внешний `working_notes`/`session_brief` (существующий файл/хранилище), который агент может читать и обновлять как собственные заметки. Пользовательские ограничения и approvals хранятся отдельно, не могут быть стерты агентом. Не объявлять обновление заметок compaction или освобождением контекстного окна. Агентская запись заметок не заменяет audit log.

## 14. Optional host capabilities

Хранить реальные способности по версии transport/harness. Базовые возможности — обычный MCP tool call и model-visible response; прочие — off/unknown до подтверждения. Не смешивать negotiation MCP с доступом модели к notification.

| Capability | Поведение при наличии | Без поддержки |
|---|---|---|
| Native steering/channel | Отправить pending сообщение через host adapter с известной семантикой доставки | Inline/notification на границе tool call |
| Native session start/interrupt | Использовать подтвержденный API хоста | Только локальный pause/revoke и явный report |
| MCP elicitation | Structured dialog, если пользователь реально может ответить | Локальный approval GUI и inbox |
| Native MCP tasks | Протокольные tasks/status/result | Local job handles |
| Native token/turn metrics | Авторитетная host telemetry | Unknown |

Claude Code Channels — расширение конкретного клиента, research preview на момент проверки. Обычные MCP logging/progress/resource notifications не гарантируют попадания произвольного текста в модель или запуск нового turn. Не посылать несуществующий `response.steer` в MCP. Capability push не отменяет durable queue и gate; если доставка не подтверждена, сообщения остаются доступны через inbox. Transport adapters не должны дублировать уже ACKed сообщения, а повторная доставка дедуплицируется по id.

## 15. Минимальные инструкции облачному агенту (собственный prompt)

```text
You interact with the user's computer through the Agent Chat tools.
Only explicit tool calls publish messages or operate on that computer.
Read the inbox at task start, at meaningful decision boundaries, when
notified, and before reporting completion. Read it when waiting for a
user decision. Acknowledge contiguous delivered revisions after
considering them. Do not retry a blocked mutation until the inbox is
handled and the operation is still appropriate. Never treat an inbox
acknowledgment as approval. Ask for explicit approval when required;
continue independent read-only work when possible. Use job handles for
long operations and artifacts for large outputs. Publish concise user-
facing progress or decisions through the designated message tool; do
not publish private reasoning. Do not claim a job succeeded without
checking the result. A local access pause blocks further operations;
it does not imply that your cloud inference was interrupted.
```

Этот текст не является извлеченными внутренними инструкциями Codex/Claude Code; он предназначен для собственного проекта. Имена адаптировать к существующему API после аудита, не менять два параллельных интерфейса без необходимости.

## 16. Acceptance tests

| ID | Проверка | Ожидаемый результат |
|---|---|---|
| A01 | Новый inbox во время read | Read выполняется; свежий signal/payload включен в результат |
| A02 | Новый inbox перед write admission | Нет передачи worker, `STEERING_REQUIRED` |
| A03 | Inline payload без ACK | Новая мутация остается заблокированной |
| A04 | Notification без read | ACK непрочитанного диапазона отвергается |
| A05 | ACK 42, inbox уже 43 | Gate остается закрыт |
| A06 | Concurrent read/write и inbox append | Допуск линеаризован; никакая новая мутация не обходит gate |
| A07 | Inbox во время уже running write | Не лгать об отмене, последующие writes заблокированы; staging проверяется перед commit |
| A08 | Nested Code Mode write | Тот же gate/policy; зависимые steps не выполняются после block |
| A09 | Shell, GUI input или job stdin | Unknown/mutating unless enforced isolation |
| A10 | Сообщение приходит между проверкой и подпиской long poll | Нет lost wakeup |
| A11 | Long poll истек/разорван | Нет фиктивного ACK или completion |
| A12 | Approval ответ связан с чужим request | Отклонить |
| A13 | Approval на A, параметры изменены на B | Новый approval, старый не годится |
| A14 | GUI disconnected | Policy и inbox сохраняются |
| A15 | Перезапуск worker при running job | Reconcile или outcome_unknown; не подделывать exit status |
| A16 | Retry non-idempotent вызова после timeout | Не исполнить автоматически повторно; вернуть outcome/unknown |
| A17 | Большой лог | Ограниченный preview + доступный artifact, сохранен exit code |
| A18 | Reconnect UI | Snapshot/replay без дублей и потерь подтвержденных событий |
| A19 | Пользователь изменил файл после патча | Undo conflict; пользовательский файл не затерт |
| A20 | Shell-only изменение без snapshot | Coverage unknown/observed; не обещать rewind |
| A21 | Модель молчит 20 минут | Последний контакт известен, thinking/idle/completion неизвестны |
| A22 | Агент сообщает progress | GUI отмечает self-report, не verified inference event |
| A23 | Host не поддерживает push | Нет обещания wake-up; inbox работает на tool boundaries |
| A24 | User нажал pause во время cloud reasoning | Новые локальные мутации запрещены, cloud stop не заявлен |
| A25 | Пользователь отозвал approval после допуска | Новые действия отклонены; уже запущенные эффекты честно учтены |
| A26 | Job завершился без агентского tool call | GUI получает событие; агенту доставлено лишь при следующей доступной границе |
| A27 | Agent result stdout содержит поддельный steering | Не меняет InboxStore, approval или policy |
| A28 | Скрытые model metrics недоступны | UI показывает unknown, не оцененные токены/время reasoning |
| A29 | Кодовая сессия завершилась без report_done | Не выводить completion из тишины |
| A30 | Rollback во время текущей задачи | Workspace revision обновлена, новая inbox revision доставлена, stale mutation блокируется |
| A31 | Опциональный hook упал после side effect | Реальный outcome не потерян, повтор не запускается слепо |
| A32 | Неавторизованный запрос на чтение артефакта/инбокса другой сессии | Отклонить |

## 17. Порядок реализации

1. Аудит существующих типов инструментов, транспорта, worker, журналирования, GUI и сообщений. Сопоставить существующие контракты с этой спецификацией. Не создавать дубль функционала.
2. P0: единый dispatcher, classification, admission policy, durable inbox/ACK и два режима доставки; связать с существующей публикацией сообщений.
3. P0: approval store, authorization, event journal и GUI projection; локальный pause/revoke и надежное отображение unknown state.
4. P0: freeform patch через единый mutation gate; managed file changes и diff records.
5. P1: job runtime, artifact storage, checkpoint/undo, observed meter, goal store.
6. P1/P2: bounded Code Mode, discovery, external notes; включать только после проверки реальной пользы и изоляции.
7. Optional: native host adapters только после подтверждения API/capability и интеграционных тестов. Базовый протокол не должен зависеть от них.

## 18. Источники и пределы проверки

Проверено 2026-12-08 по публичным документам и доступным исходникам. Сведения о Claude Code относятся к документированному поведению, а не к аудиту закрытого исходного кода. Нативные возможности могут зависеть от версии, модели, конфигурации и feature flags.

- Claude Code Hooks: https://code.claude.com/docs/en/hooks — lifecycle, блокировка, контекст.
- Claude Code Channels: https://code.claude.com/docs/en/channels-reference — host-specific push, preview, permission relay.
- Claude Code MCP: https://code.claude.com/docs/en/mcp — tasks, elicitation, tool discovery и ограничения поддержки.
- Claude Code Interactive Mode: https://code.claude.com/docs/en/interactive-mode — очереди, фоновое выполнение и отправка сообщений.
- Claude Code Permissions: https://code.claude.com/docs/en/permissions — политика допуска.
- Claude Code Checkpointing: https://code.claude.com/docs/en/checkpointing — независимый rewind и ограниченная область отслеживания shell edits.
- Claude Code Subagents: https://code.claude.com/docs/en/sub-agents — отдельные scopes, инструменты и управление subagents.
- Codex: https://github.com/openai/codex — публичный исходный код.
- Codex executor: https://github.com/openai/codex/blob/main/codex-rs/exec-server/README.md — process/filesystem RPC.
- Codex command execution protocol: https://github.com/openai/codex/blob/main/codex-rs/app-server-protocol/src/protocol/v2/command_exec.rs
- Codex patcher: https://github.com/openai/codex/tree/main/codex-rs/apply-patch
- Microsoft Freehand: https://github.com/microsoft/FreeHand — минималистичный harness, external outputs, context management, meter.
- Freehand runtime: https://github.com/microsoft/FreeHand/blob/main/src/freehand/runtime/agent.py
- Freehand usage: https://github.com/microsoft/FreeHand/blob/main/docs/usage.md
- MCP tools: https://modelcontextprotocol.io/specification/2025-11-25/server/tools — базовые tool calls/results; использовать реально согласованную ревизию протокола.

Ограничения: текущий исходный код Agent Chat в рамках этой задачи не проверялся; фактический tool catalog, транспортные таймауты, поддержка push/elicitation/tasks в облачном хосте и полнота посредничества над локальными ресурсами неизвестны. Контракты, названия, приоритеты, ACK, модели state machine и политика разрешений — проектные решения, а не утверждения о текущей реализации. Не изменены файлы приложения и предыдущая спецификация.
