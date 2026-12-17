# AgentChat · Инструменты облачных субагентов Dot

Спецификация по локальным исходникам на 17 декабря 2026 года. Статус документа — инвентаризация и предложения по развитию. Регистрацию через Configure выполняет владелец. Предлагаемые имена не входят в действующий контракт.

## 1. Как устроена система

**Dot управляет собственными облачными субагентами.** В этом документе Worker — роль подключения к AgentChat, которую может получить субагент Dot. Идентификатор подключения не доказывает существование конкретного облачного процесса. Отдельная сессия Codex для этой архитектуры не требуется. Распаковка Codex служит источником контрактов инструментов.

| Участник | Ответственность | Что можно проверить |
|---|---|---|
| Dot и облачная платформа | Запуск, продолжение и остановка субагента, выбор модели, контекст, нативные инструменты | Только те сведения, которые платформа или контроллер явно передали |
| Субагент Dot | Выбирает инструмент, читает результат и новые указания, корректирует действия | Вызовы AgentChat и явные сообщения |
| Контроллер AgentChat | Координирует заявки через существующие managed-инструменты, передаёт подтверждения | Запрос, подтверждение и известный статус маршрута |
| AgentChat MCP | Проверяет принадлежность вызова, исполняет локальную операцию, сохраняет результат и сообщает о steering | Начало и результат локальной работы, сообщения и ACK |

Облачный субагент может выполнить нативный вызов в обход AgentChat. Инструкция предпочитать managed-аналоги помогает выбрать маршрут, но не обеспечивает перехват. Не показывать недоступные действия как наблюдаемые. Отсутствие запросов, завершение задачи, отключение канала и остановка субагента — четыре разных события.

## 2. Что уже есть

В Configure доступен профиль из 38 имён. К 19 исходным добавлены шесть инструментов работы с кодом, семь методов MCP Bridge, два метода Code Mode и четыре инструмента для отмены операции, изменения размера терминала, чтения и обновления плана. Владелец включает профиль вручную.

| Инструмент | Что делает | Существенные отличия |
|---|---|---|
| `managed_exec_command` | Запускает локальную команду, поддерживает рабочую папку, оболочку, тайм-аут и ранний возврат | Команда исполняется с правами пользователя ОС. При продолжении возвращается `session_id` |
| `managed_write_stdin` | С пустой строкой опрашивает операцию, с непустой передаёт ввод в открытый канал | С `output_cursor` отдаёт новые байтовые страницы, без него оставляет совместимый накопительный preview. `tty=true` включает Windows ConPTY с общим VT-выводом; `pipe_input=true` включает stdin без PTY. Непустой ввод нельзя автоматически повторять |
| `managed_apply_patch` | Изменяет файлы по документу Codex, включая добавление, перенос и удаление | Парсер и сопоставление строк взяты из Codex. Запись и попытка отката реализованы в AgentChat. Откат не гарантирует транзакционность файловой системы |
| `managed_view_image` | Возвращает изображение с диска в ответе MCP | Поддерживаемые форматы и размеры определяет модуль изображений AgentChat |
| `managed_read_file` | Читает текст с заданной строки | Смещение с 1, результат ограничен по объёму. Собственное дополнение AgentChat |
| `managed_list_dir` | Выдаёт отсортированную страницу каталога | Смещение с 1. Собственное дополнение AgentChat |

Типизированные файловые инструменты ограничены выбранным или заранее разрешённым рабочим каталогом. Допускаются только относительные пути; чтение не требует подписи, а `managed_apply_patch` идёт через существующий подписанный запрос `owner_message_id` с теми же проверками и контрольной точкой. Команды и внешние MCP требуют явного локального допуска Host: они работают с правами ОС, а рабочая папка не является песочницей. Одно приглашение Worker не выдаёт такой допуск. Прежние scoped методы остаются совместимыми.

## 3. Steering на границе вызовов

1. Перед приёмом работы проверить `run_id`, `runtime_token`, `assignment_id` и актуальность маршрута. Токен не включать в видимую историю или исходный код сценария.
2. Перед изменениями проверить очередь владельца и ревизию. При ожидающем сообщении вернуть `STEERING_REQUIRED`. Повторить проверку при фактическом допуске к исполнению после очереди. Чтения могут вернуть результат вместе с уведомлением.
3. Во время ожидания отслеживать завершение, тайм-аут и новое сообщение. При сообщении вернуть управление с идентификатором незавершённой операции. Запущенная команда может продолжать работу.
4. После операции проверить очередь повторно. Сохранить результат или диагностику и передать уведомление `steering`, если оно есть. Уведомление само по себе не подтверждает доставку содержимого.
5. Субагент вызывает `managed_read_inbox`, обрабатывает полученное, подтверждает конкретные сообщения через `managed_ack_message` и пересматривает следующие действия. ACK не подтверждает личность автора и не означает выполнение задачи.

Во время облачной генерации без обращения к AgentChat доставить сообщение этим механизмом невозможно. Время реакции зависит от следующего вызова или уже открытого ожидания. Система не обещает прервать рассуждение модели или возобновить завершившийся облачный ход.

## 4. План, цель и назначение

| Объект | Что хранит | Жизненный цикл |
|---|---|---|
| Назначение AgentChat | Кто обслуживает данный чат и через какой маршрут | Пока активно назначение |
| `update_plan` | Пояснение и упорядоченный список шагов со статусами | Обновляется по ходу работы |
| Goal в Codex | Сохраняемая цель потока, статус, лимиты и расход ресурсов | Может жить дольше одного хода |

В текущем AgentChat отдельного управляемого объекта Goal, аналогичного Codex, в каталоге и коде приложения не обнаружено. Для плана он не требуется. В Codex обработчик `update_plan` разбирает `plan` и необязательное `explanation` и отправляет `PlanUpdate`. Статусы шага — `pending`, `in_progress` и `completed`. Спецификация допускает максимум один активный шаг. В специальном режиме Plan сам вызов отключён.

Configure включает `managed_get_plan` и `managed_update_plan`. План хранится в чате с оптимистическим контролем ревизии; операции привязаны к текущему назначению и подтверждённому inbox. Завершение всех шагов не вызывает `managed_finish_task` и не меняет права.

## 5. Code Mode, exec и wait

В Codex Code Mode позволяет модели отправить короткую программу на JavaScript. В новом изоляте V8 программа обращается к предоставленным инструментам через `tools`, фильтрует промежуточные данные и выдаёт выбранные результаты. Большие исходные данные могут остаться внутри среды исполнения. Код обязан дождаться нужных Promise до завершения программы.

| Пара | Что исполняется | Что ожидается |
|---|---|---|
| `exec_command` / `write_stdin` | Команда оболочки ОС | Процесс, вывод и ввод через `session_id` |
| `exec` / `wait` | JavaScript с вызовами инструментов | Выполнение программы через `cell_id`, новый вывод и завершение |
| `managed_read_inbox` | Ожидание указаний через MCP | Новое сообщение либо истечение интервала |
| `wait_agent` Codex | Координация агентов внутри Codex | Состояние агента, известного Codex. Не применяется к субагентам Dot |

Пример. Нужно найти 40 реализаций интерфейса и вернуть только сигнатуры методов. Один сценарий может получить список файлов, прочитать нужные фрагменты, убрать дубликаты и выдать компактную таблицу. Если для этого хватает одной команды поиска, использовать `managed_exec_command`. Code Mode особенно полезен при объединении разных инструментов и условных переходах.

### Основной путь AgentChat

Для составных задач Worker вызывает `managed_exec`, внутри которого AgentChat запускает JavaScript в отдельном локальном процессе Node.js. Для одного короткого действия можно вызвать соответствующий `managed_*` напрямую. Отсутствие имён на снимке не доказывает ограничение Sol. По сообщению владельца, при проверке сервер был выключен и профиль ещё не был включён. Наличие Code Mode у родительского Dot не устанавливает возможности конкретного субагента.

Требуется установленный Node.js. Проверенная версия на Windows — 22.15.0. Приложение ищет исполняемый файл в стандартной установке Node.js и в абсолютных каталогах PATH. Загружать проектные зависимости не требуется. При отсутствии Node оператор получает ошибку, а отдельные MCP-методы остаются доступны. Configure выполняется вручную владельцем.

| Метод | Вход дополнительно к маршруту Worker | Результат |
|---|---|---|
| `managed_exec` | `code` — тело асинхронной функции. Необязательные `request_id`, `yield_time_ms`, `max_output_tokens` | `cell_id`, `status`, `output`, `operation_ids`, `cursor`, `next_cursor`, `has_more`, `steering`, при ошибке `error` |
| `managed_wait` | `cell_id`. Необязательные `cursor`, `yield_time_ms`, `max_tokens` и `terminate` | Следующая страница того же запуска, без повторного исполнения кода |

Статусы — `running`, `completed`, `failed`, `interrupted` и `terminated`. Даже при конечном статусе нужно дочитать страницы, пока `has_more` истинно. Курсор задаёт позицию в массиве записей. По умолчанию клиент получает ещё не отданные записи. Для повторного чтения передать точный курсор. Бюджет подбирает целые записи с приближением четыре байта на токен, первая запись выдаётся целиком. Время ожидания по умолчанию 10 секунд, максимум 60 секунд за один вызов. Для повторного запроса используйте тот же `request_id` и идентичный код. Дедупликация действует, пока результат хранится в памяти процесса. После потери сессии проверяйте последствия отдельно.

### Пример локального сценария

Поле `code` содержит JavaScript. Ключи подключения заполняет AgentChat вне сценария. В этом примере модель получает только размеры и первые строки двух исходников.

```javascript
const files = ["src/main.rs", "src/mcp.rs"];
const rows = await Promise.all(files.map(async path => {
    const result = await tools.read_file({path, limit: 50});
    if (result.status !== "succeeded") return {path, status: result.status, id: result.operation_id};
    return {path, characters: result.output.length, first: result.output.split("\n")[0]};
}));
return rows;
```

Сценарию доступны 13 методов в `tools`. Можно использовать короткое имя или имя с префиксом `managed_`. Это шесть операций из раздела 2 и семь методов из раздела 6. Прямого доступа к контроллеру, сообщениям, ACK, произвольным токенам, запуску нового `managed_exec` или управлению субагентами через `tools` нет.

- `text(value)`, `notify(value)` и `console.log(...)` добавляют записи вывода. `return` возвращает итоговую запись. Для ранней отдачи управления вызывается `await yield_control()`. Это не барьер ожидания следующего `managed_wait`.
- `await sleep(ms)` приостанавливает сценарий. `store(key,value)` и `load(key)` работают с JSON в памяти текущего назначения. Не хранить секреты. При смене назначения другой Worker не получает эти данные.
- Ожидать все Promise. Начинать shell с `output_cursor:{stdout:0,stderr:0}`, дочитывать `tools.write_stdin({session_id, chars:"", output_cursor:next_output_cursor})`. Повторять пустой запрос с последним обработанным курсором, не повторять stdin при неопределённом исходе. Проверять `has_more_output` и `output_delta.*.dropped_bytes` даже после завершения. Для JavaScript использовать собственные `cell_id`, `cursor` и `managed_wait`.
- При новой инструкции или смене контекста AgentChat завершает сценарий со статусом `interrupted`. После чтения и подтверждения сообщения Worker строит новый сценарий. `terminate=true` завершает JavaScript. Уже отправленные внешние операции, патчи и запущенные процессы могут иметь последствия. Сверить `operation_ids` с журналом.
- Ограничения на один запуск — 256 КиБ исходного кода, пять минут, до 32 одновременных и 256 суммарных вызовов, 1 МиБ вывода и 4096 записей. Одновременно разрешены четыре сценария на назначение. Результат хранится в памяти десять минут после окончания с очисткой при следующем запуске. Память `store` ограничена 256 КиБ на назначение, неактивные записи очищаются при последующих запусках после часа простоя.
- Node.js исполняет сценарий в самостоятельном процессе. Вызовы настоящих дочерних операций связываются с Code Mode по `operation_id` родителя и порядковому номеру вызова. Сценарий не выдаёт больше разрешений, чем прямой вызов. Журнал обновляет существующую карточку по мере вывода, завершения и ошибки; нативные вызовы Dot/Codex за пределами Agent Chat в журнал не попадают.

## 6. MCP Bridge через установленный Codex

AgentChat остаётся MCP-сервером для Worker. Для внешних серверов он запускает установленный Codex App Server по stdio с обычной конфигурацией Codex. Мост создаёт временный поток `thread/start` с `ephemeral: true` и рабочим каталогом назначения. Вызова `turn/start` нет. Модель Codex и кодексные субагенты для маршрутизации не требуются. Мост не пишет собственный список внешних серверов. Целевой сервер должен быть доступен учётной записи и окружению используемого App Server.

| Метод Worker | Назначение | Интерфейс Codex |
|---|---|---|
| `managed_list_mcp_servers` | Имена серверов, окружение, возможности, статус, число инструментов | `mcpServerStatus/list` |
| `managed_list_mcp_tools` | Контракты инструментов выбранного сервера | `mcpServerStatus/list` |
| `managed_tool_search` | Поиск по имени сервера, имени инструмента и описанию. Имя имеет больший вес | `mcpServerStatus/list` и локальная сортировка |
| `managed_list_mcp_resources` | Опубликованные ресурсы | `mcpServerStatus/list` |
| `managed_list_mcp_resource_templates` | Шаблоны URI | `mcpServerStatus/list` |
| `managed_read_mcp_resource` | Чтение по `server` и `uri` | `mcpServer/resource/read` |
| `managed_call_mcp_tool` | Вызов по `server`, `tool` и объекту `arguments` | `mcpServer/tool/call` |

Для списков `offset` начинается с 1. `limit` до 100. Ответы содержат `mcp.items`, `mcp.total` и `mcp.next_offset`. Для вызова возвращается объект `mcp` с полями исходного ответа, включая `content` и при наличии `structuredContent`. Проверять `status` и `mcp.isError`. При преждевременном выходе из ожидания использовать `session_id` для опроса через `managed_write_stdin` с пустым вводом. Если несколько регистраций совпали, укажите `environment_id`. Выбор имён и схем производится по фактическому каталогу.

Пример поиска схем без выполнения внешнего действия:

```javascript
const found = await tools.tool_search({query: "scene", limit: 5});
if (found.status !== "succeeded") return found;
return found.mcp.items.map(({server, tool, inputSchema}) => ({server, tool, inputSchema}));
```

Внешний вызов считается потенциальным изменением. Перед отправкой повторно проверяются разрешение и steering. Мост фильтрует сам AgentChat по имени, локальному адресу и признакам каталога. Не строить цепочки циклических прокси. Интерактивные запросы App Server на этом служебном соединении не подтверждаются. При неоднозначном результате сетевой операции не повторять действие автоматически. Транспорт не скрывает содержимое аргументов и ответов в истории локальной операции. Не передавать в аргументах пользовательские токены.

Временное соединение повторно используется в пределах назначения и каталога, пока оно активно. Неиспользуемое соединение освобождается при периодической проверке. После смены конфигурации старый поток может видеть прежнюю версию до переподключения. Прямые обращения облачного Dot к другим серверам не проходят через мост.

## 7. Справочник инструментов Codex по локальной распаковке

Указаны имена из реестра, связанных спецификаций и двух версий совместной работы. Набор зависит от настроек хоста, флагов и модели. В таблице приведены короткие имена, кроме случаев, где пространство имён помогает различить назначение. Динамические плагины, пользовательские MCP-серверы и инструменты конкретного облачного окружения меняют набор при запуске. Они не образуют фиксированного списка.

| Семейство | Имена | Что делать в AgentChat |
|---|---|---|
| Выполнение | `exec_command`, `write_stdin` | Сохранить существующую пару. В Codex есть и однократный вариант команды без продолжения |
| Изменение и просмотр | `apply_patch`, `view_image` | Использовать реализованные аналоги |
| Окружение | `environment_info`, `wait_for_environment` | Предусмотреть сведения об ОС, cwd, доступных оболочках и возможностях. Ожидание нужно только при асинхронном старте среды |
| Список шагов | `update_plan` | Отложить до решения о представлении плана |
| Взаимодействие | `request_user_input`, `request_user_input_async`, `send_message_to_user_async` | Для сообщений уже есть `managed_send_message`. Для вопросов понадобятся идентификатор, варианты и связь ответа с вопросом |
| Разрешения | `request_permissions` | Реализовывать только при появлении разных профилей доступа. Подтверждение личности владельца решает другую задачу |
| Время | `clock.curr_time`, `clock.sleep` | Для ожидания новых указаний использовать `managed_read_inbox`. Пауза по таймеру полезна для других задач |
| Code Mode | `exec`, `wait` | См. раздел 5 |
| Ресурсы MCP | `list_mcp_resources`, `list_mcp_resource_templates`, `read_mcp_resource` | См. раздел 6 |
| Обнаружение | `tool_search`, `list_available_plugins_to_install`, `request_plugin_install` | Каталог подключений и установку контролирует хост |
| Поиск в сети | `web_search` | Облачная возможность. Не выводить доступность из присутствия локальной спецификации |
| Контекст | `new_context`, `get_context_remaining` | Состояние контекста облачного субагента известно его хосту |
| Настройки | `codex_settings.list`, `codex_settings.update` | Настройки Codex не управляют Dot |
| Долгосрочные цели | `goals.get_goal`, `goals.create_goal`, `goals.update_goal` | Отдельная функция хоста. Не оценивать расход токенов Dot без данных платформы |
| Субагенты Codex, первая версия | `spawn_agent`, `send_input`, `resume_agent`, `wait_agent`, `close_agent` | Не переносить для управления Dot |
| Субагенты Codex, вторая версия | `spawn_agent`, `send_message`, `followup_task`, `wait_agent`, `list_agents`, `interrupt_agent`, `stop_agent` | Использовать подтверждаемые события собственного контроллера Dot. Не имитировать нативную остановку |
| Модели субагентов | `list_agent_models` | Получать список от реального поставщика |
| Тестовая синхронизация | `test_sync_tool` | Внутренние тесты Codex |
| Расширения | Внешние MCP, динамические спецификации, инструменты расширений | Инвентаризировать для конкретного подключения |

### Проверка на реальной конфигурации

Владелец запускает AgentChat и обновляет профиль через Configure. В новой сессии Sol проверить доступность методов, выполнить короткий сценарий с чтением файла, затем поиск инструмента реального сервера. Проверить steering из чата во время ожидания. Локальный интеграционный тест использует тестовый сервер и установленный Codex без запуска модели.

### Приёмочные сценарии

| Сценарий | Ожидаемый результат |
|---|---|
| Владелец меняет задачу во время команды | В ожидании приходит steering, сохранён идентификатор процесса, следующий патч до ACK отклоняется |
| Worker переподключён к другому чату | Старый идентификатор задания не даёт прочитать вывод и отправить stdin |
| Контроллер передал запрос на остановку | В UI виден запрос. Факт остановки подтверждается отдельно |
| Прямой вызов нативного инструмента Dot | AgentChat не создаёт фиктивную запись |
| Внешний сервер даёт только tools | Каталог ресурсов может быть пустым, вызовы проверяются через интерфейс tools |
| Сценарий Code Mode получил steering между чтением и записью | Новая запись не стартует, ранее запущенные операции остаются видимыми |

## 8. Реестр AgentChat

Следующие таблицы извлечены из исходников AgentChat. Знак вопроса у параметра означает необязательное поле. В таблицах указаны ключи, без типов и ограничений значений. Точные схемы предоставляет `tools/list`. Наличие метода в серверном каталоге не предоставляет полномочий его вызова.


### Прежний профиль Worker · 19 имён

| Имя | Поля запроса |
|---|---|
| `read_chat_skill` | `section?` |
| `managed_connect` | `run_id`, `invitation` |
| `managed_status` | `run_id`, `runtime_token` |
| `managed_read_inbox` | `run_id`, `runtime_token`, `assignment_id?`, `wait_ms?` |
| `managed_ack_message` | `run_id`, `runtime_token`, `assignment_id`, `message_id` |
| `managed_read_conversation` | `run_id`, `runtime_token`, `assignment_id`, `before_id?`, `limit?` |
| `managed_get_project_context` | `run_id`, `runtime_token`, `assignment_id` |
| `managed_report_activity` | `run_id`, `runtime_token`, `detail`, `assignment_id?` |
| `managed_send_message` | `run_id`, `runtime_token`, `assignment_id`, `text`, `request_id`, `kind?`, `document?`, `reply_to_message_id?` |
| `managed_finish_task` | `run_id`, `runtime_token`, `assignment_id`, `message_id` |
| `managed_disconnect` | `run_id`, `runtime_token`, `disconnect_reason`, `assignment_id?` |
| `managed_request_owner_authorization` | `run_id`, `runtime_token`, `assignment_id`, `request_id`, `message_id` |
| `managed_verify_owner_message` | `run_id`, `runtime_token`, `assignment_id`, `message_id` |
| `managed_read_project_file` | `run_id`, `runtime_token`, `assignment_id`, `request_id`, `path`, `owner_message_id?` |
| `managed_project_read_result` | `run_id`, `runtime_token`, `assignment_id`, `operation_id` |
| `managed_request_patch` | `run_id`, `runtime_token`, `assignment_id`, `request_id`, `owner_message_id`, `patch` |
| `managed_project_operation_result` | `run_id`, `runtime_token`, `assignment_id`, `operation_id` |
| `managed_read_markdown_attachment` | `run_id`, `runtime_token`, `assignment_id`, `message_id` |
| `managed_read_image` | `run_id`, `runtime_token`, `assignment_id`, `message_id` |

### Дополнение Configure · 6 имён

| Имя | Поля запроса |
|---|---|
| `managed_exec_command` | `run_id`, `runtime_token`, `assignment_id`, `owner_message_id`, `cmd`, `workdir?`, `shell?`, `login?`, `tty?`, `pipe_input?`, `cols?`, `rows?`, `yield_time_ms?`, `timeout_ms?`, `max_output_tokens?`, `request_id?`, `output_cursor?`, `output_window_bytes?` |
| `managed_write_stdin` | `run_id`, `runtime_token`, `assignment_id`, `session_id`, `chars`, `yield_time_ms?`, `max_output_tokens?`, `output_cursor?`, `output_window_bytes?` |
| `managed_apply_patch` | `run_id`, `runtime_token`, `assignment_id`, `patch`, `owner_message_id`, `yield_time_ms?`, `request_id?` |
| `managed_read_file` | `run_id`, `runtime_token`, `assignment_id`, `path`, `offset?`, `limit?`, `request_id?` |
| `managed_list_dir` | `run_id`, `runtime_token`, `assignment_id`, `path?`, `offset?`, `limit?`, `request_id?` |
| `managed_view_image` | `run_id`, `runtime_token`, `assignment_id`, `path`, `request_id?` |

### Code Mode и MCP Bridge · 9 имён

| Имя | Поля запроса |
|---|---|
| `managed_list_mcp_servers` | `run_id`, `runtime_token`, `assignment_id`, `request_id?`, `environment_id?`, `yield_time_ms?`, `offset?`, `limit?` |
| `managed_list_mcp_tools` | `run_id`, `runtime_token`, `assignment_id`, `server`, `request_id?`, `environment_id?`, `yield_time_ms?`, `offset?`, `limit?` |
| `managed_list_mcp_resources` | `run_id`, `runtime_token`, `assignment_id`, `server`, `request_id?`, `environment_id?`, `yield_time_ms?`, `offset?`, `limit?` |
| `managed_list_mcp_resource_templates` | `run_id`, `runtime_token`, `assignment_id`, `server`, `request_id?`, `environment_id?`, `yield_time_ms?`, `offset?`, `limit?` |
| `managed_read_mcp_resource` | `run_id`, `runtime_token`, `assignment_id`, `server`, `uri`, `request_id?`, `environment_id?`, `yield_time_ms?` |
| `managed_call_mcp_tool` | `run_id`, `runtime_token`, `assignment_id`, `owner_message_id`, `server`, `tool`, `arguments?`, `request_id?`, `environment_id?`, `yield_time_ms?` |
| `managed_tool_search` | `run_id`, `runtime_token`, `assignment_id`, `query`, `server?`, `request_id?`, `environment_id?`, `yield_time_ms?`, `offset?`, `limit?` |
| `managed_exec` | `run_id`, `runtime_token`, `assignment_id`, `code`, `yield_time_ms?`, `max_output_tokens?`, `request_id?` |
| `managed_wait` | `run_id`, `runtime_token`, `assignment_id`, `cell_id`, `yield_time_ms?`, `max_tokens?`, `terminate?`, `cursor?` |

### Управляющие и специализированные методы вне профиля Worker · 14 имён

| Имя | Поля запроса |
|---|---|
| `managed_pair_controller` | `setup_invitation` |
| `managed_choose_leader` | `controller_token`, `request_id`, `model?` |
| `managed_control_events` | `controller_token?`, `run_id?`, `runtime_token?`, `after_seq?`, `wait_ms?` |
| `managed_control_feedback` | `request_id`, `revision`, `outcome`, `detail`, `controller_token?`, `run_id?`, `runtime_token?` |
| `managed_control_handoff` | `controller_token`, `request_id` |
| `managed_prepare_replacement` | `controller_token`, `request_id`, `previous` |
| `managed_session_change_status` | `request_id`, `change_invitation` |
| `managed_session_change_feedback` | `request_id`, `change_invitation`, `revision`, `change_outcome`, `change_reason?` |
| `managed_complete_session_change` | `request_id`, `change_invitation`, `revision`, `old_run_id`, `previous`, `old_assignment_id?`, `old_chat_id?` |
| `managed_ack_launch` | `run_id`, `invitation`, `accept` |
| `managed_update_stop` | `run_id`, `invitation`, `disposition` |
| `managed_wait_leader` | `run_id`, `runtime_token`, `assignment_id`, `after_seq?`, `wait_ms?` |
| `managed_propose_allocation` | `run_id`, `runtime_token`, `assignment_id`, `request_id`, `proposal_kind`, `detail` |
| `managed_read_leader_advice` | `controller_token`, `after_seq?` |

### Другие методы общего каталога · 46 имён

Эти методы не добавляются в профиль Worker. У них собственные контракты подключения и прав. Не использовать их для обхода политики текущего назначения.

- `ask_question`
- `request_operation_permission`
- `list_operation_permissions`
- `read_file`
- `get_file_checkpoint`
- `restore_file_checkpoint`
- `apply_patch`
- `inbox_status`
- `read_inbox`
- `ack_inbox`
- `prepare_diff_review`
- `get_project_context`
- `get_terminal_environment`
- `request_terminal`
- `request_local_tool`
- `read_local_tool_output`
- `cancel_local_tool`
- `get_local_tool_result`
- `wait_local_tool_result`
- `connect_agent`
- `pull_messages`
- `send_message`
- `validate_message`
- `read_message_image`
- `send_image`
- `set_agent_activity`
- `wait_message`
- `agent_status`
- `ack_message`
- `message_status`
- `disconnect_agent`
- `owner_capabilities`
- `request_owner_registration`
- `request_owner_message_confirmation`
- `request_owner_action_confirmation`
- `execute_signed_agent_chat_close`
- `request_owner_proposal_confirmation`
- `request_owner_message_signing`
- `get_owner_message_signing_grant`
- `get_owner_message_receipt`
- `get_owner_identity_status`
- `wait_owner_identity`
- `request_approval`
- `wait_approval`
- `get_approval_status`
- `execute_approved_close`

## 9. Где сверять реализацию

Пути указаны относительно соответствующего репозитория.

### Codex · codex-rs

- `core/src/tools/spec_plan.rs`
- `core/src/tools/registry.rs`
- `core/src/tools/handlers/plan.rs`
- `core/src/tools/handlers/plan_spec.rs`
- `protocol/src/plan_tool.rs`
- `tools/src/goal_spec.rs`
- `core/src/tools/handlers/mcp_resource_spec.rs`
- `core/src/tools/code_mode/execute_spec.rs`
- `core/src/tools/code_mode/wait_spec.rs`
- `code-mode-protocol/src/description.rs`
- `core/src/tools/handlers/unified_exec.rs`
- `core/src/tools/hosted_spec.rs`

### AgentChat

- `src/mcp.rs`
- `src/mcp_managed.rs`
- `src/codex_mcp.rs`
- `src/mcp_coding.rs`
- `src/coding/mod.rs`
- `src/store/pool_store.rs`
- `src/store/proxy_store.rs`
- `src/mcp_coding_tests.rs`
- `skill_sections/managed_pool.md`
- `AGENT_WORKER_TRANSPORT.md`

- `src/code_mode.rs`
- `src/code_mode_host.js`
- `src/mcp_bridge.rs`

## Дополнения Agent Chat

Отмена запрашивается по собственному operation_id через карточку или managed_cancel_operation. Она не совпадает со steering и не откатывает побочные эффекты. Windows ConPTY включается явно, поддерживает managed_resize_terminal; обычные процессы сохраняют раздельные stdout и stderr. Для Rust/Cargo --message-format=json даёт диагностические записи и навигацию в Rune без замены сырого вывода. managed_get_plan и managed_update_plan хранят валидированный план на уровне конкретного чата с контролем ревизии.
