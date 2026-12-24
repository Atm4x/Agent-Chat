# AgentChat · Инструменты облачных субагентов Dot

Историческая спецификация по локальным исходникам на 17 декабря 2026 года, обновлённая 22 декабря 2026 года после удаления подписанного администрирования Dot. Статус документа — инвентаризация и предложения по развитию. Регистрацию локального MCP-профиля через Configure выполняет владелец. Предлагаемые и исторические имена из таблиц ниже не входят в действующий контракт.

**Актуальный контракт администрирования:** любой подключённый локальный MCP-процесс, пока Agent Chat запущен, вызывает `managed_admin_action(action, parameters)` без Ed25519-ключа, challenge, nonce, гранта, подписанного конверта или runtime identity. Действуют точные allowlist-поля действия, UUID `request_id` для идемпотентных записей, ревизии, проверки активного чата, назначения и состояния хоста. Администрирование не запускает и не останавливает реальный хост, не исполняет команды и не выдаёт права ОС. Старые `managed_dot_*`, `managed_host_bind_sender` и `managed_host_send_signed` удалены. Единственная подпись авторства сообщения — Windows Hello владельца для его сообщений. Подробности: [DOT_LIFECYCLE.md](DOT_LIFECYCLE.md) и MCP `tools/list`.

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

Через Configure доступен локальный MCP-профиль Agent Chat. Его актуальный состав определяется `tools/list` и `src/codex_mcp.rs`, а не историческим счётом имён ниже. Владелец включает профиль вручную.

| Инструмент | Что делает | Существенные отличия |
|---|---|---|
| `managed_exec_command` | Запускает локальную команду, поддерживает рабочую папку, оболочку, тайм-аут и ранний возврат | Команда исполняется с правами пользователя ОС. При продолжении возвращается `session_id` |
| `managed_write_stdin` | Передаёт непустой ввод в открытый канал; наблюдение только через managed_get_operation | Возвращает байтовые страницы; отсутствующий курсор означает нулевую позицию. Для наблюдения использовать managed_get_operation. `tty=true` включает Windows ConPTY с общим VT-выводом; `pipe_input=true` включает stdin без PTY. Непустой ввод нельзя автоматически повторять |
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
5. Субагент вызывает `managed_read_inbox`, обрабатывает полученное, подтверждает конкретные сообщения через `managed_report_signature_check` и пересматривает следующие действия. Это приём точной ревизии в составе вердикта, не отдельный вызов; он сам по себе не подтверждает личность и не означает выполнение задачи.

Во время облачной генерации без обращения к AgentChat доставить сообщение этим механизмом невозможно. Время реакции зависит от следующего вызова или уже открытого ожидания. Система не обещает прервать рассуждение модели или возобновить завершившийся облачный ход.

## 4. План, цель и назначение

| Объект | Что хранит | Жизненный цикл |
|---|---|---|
| Назначение AgentChat | Кто обслуживает данный чат и через какой маршрут | Пока активно назначение |
| `update_plan` | Пояснение и упорядоченный список шагов со статусами | Обновляется по ходу работы |
| Goal в Codex | Сохраняемая цель потока, статус, лимиты и расход ресурсов | Может жить дольше одного хода |

В текущем AgentChat отдельного управляемого объекта Goal, аналогичного Codex, в каталоге и коде приложения не обнаружено. Для плана он не требуется. В Codex обработчик `update_plan` разбирает `plan` и необязательное `explanation` и отправляет `PlanUpdate`. Статусы шага — `pending`, `in_progress` и `completed`. Спецификация допускает максимум один активный шаг. В специальном режиме Plan сам вызов отключён.

Configure включает `managed_get_plan` и `managed_update_plan`. План хранится в чате с оптимистическим контролем ревизии; операции привязаны к текущему назначению и подтверждённому inbox. Завершение всех шагов не завершает назначение и не меняет права.

## 5. Code Mode, exec и wait

В Codex Code Mode позволяет модели отправить короткую программу на JavaScript. В новом изоляте V8 программа обращается к предоставленным инструментам через `tools`, фильтрует промежуточные данные и выдаёт выбранные результаты. Большие исходные данные могут остаться внутри среды исполнения. Код обязан дождаться нужных Promise до завершения программы.

| Пара | Что исполняется | Что ожидается |
|---|---|---|
| `exec_command` / `write_stdin` | Команда оболочки ОС | Процесс и вывод через `operation_id`; `session_id` только для открытого ввода |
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
- Ожидать все Promise. Начинать shell с `output_cursor:{stdout:0,stderr:0}`, дочитывать `tools.get_operation({operation_id, output_cursor:next_output_cursor})` или `tools.wait_operation(initial, {on_page})`. Повторять пустой запрос с последним обработанным курсором, не повторять stdin при неопределённом исходе. Проверять `has_more_output` и `output_delta.*.dropped_bytes` даже после завершения. Для JavaScript использовать собственные `cell_id`, `cursor` и `managed_wait`.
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

Для списков `offset` начинается с 1. `limit` до 100. Ответы содержат `mcp.items`, `mcp.total` и `mcp.next_offset`. Для вызова возвращается объект `mcp` с полями исходного ответа, включая `content` и при наличии `structuredContent`. Проверять `status` и `mcp.isError`. При преждевременном выходе из ожидания наблюдать существующую операцию через `managed_get_operation(operation_id)`. Если несколько регистраций совпали, укажите `environment_id`. Выбор имён и схем производится по фактическому каталогу.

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

Следующие таблицы извлечены из исходников AgentChat. Знак вопроса у параметра означает необязательное поле. В таблицах указаны ключи, без типов и ограничений значений. Точные схемы предоставляет `tools/list`. Маршрутные поля `run_id`, `runtime_token`, `assignment_id` в этих внутренних таблицах подставляются сервером для обычного подключённого MCP-сеанса; модель не должна передавать их вручную. Наличие метода в серверном каталоге не предоставляет полномочий его вызова.


### Прежний профиль Worker · 19 имён

| Имя | Поля запроса |
|---|---|
| `read_chat_skill` | `section?` |
| `managed_connect` | `model?`, `agent_ref?`, `slot_id?`, `agent_name?`, `wait_ms?` (Worker; separate designated Leader route documented in leader skill) |
| `managed_status` | `run_id`, `runtime_token` |
| `managed_read_inbox` | `run_id`, `runtime_token`, `assignment_id?`, `wait_ms?` |
| `managed_report_signature_check` | `run_id`, `runtime_token`, `assignment_id`, `message_id`, `expected_revision`, `signature_state` |
| `managed_search_files` | `run_id`, `runtime_token`, `assignment_id`, `query`, `path?`, `scope?`, `limit?`, `request_id?` |
| `managed_lsp` | `server` (rust-analyzer / clangd), `project?`, `owner_message_id`, `queries`, `timeout_ms?`, `yield_time_ms?`, `request_id?` |
| `managed_preview_ui` | `run_id`, `runtime_token`, `assignment_id`, `jsx`, `width?`, `height?` |
| `managed_read_history` | `run_id`, `runtime_token`, `assignment_id`, `before_id?`, `limit?`, `scope?`, `message_id?`, `include_visuals?`, `include_document?` |
| `managed_get_project_context` | `run_id`, `runtime_token`, `assignment_id` |
| `managed_report_activity` | `run_id`, `runtime_token`, `detail`, `assignment_id?` |
| `managed_send_message` | `run_id`, `runtime_token`, `assignment_id`, `text`, `request_id`, `kind?`, `document?`, `reply_to?`, `finish_through_message_id?` |
| `managed_disconnect` | `run_id`, `runtime_token`, `disconnect_reason`, `assignment_id?` |
| `managed_request_owner_authorization` | `run_id`, `runtime_token`, `assignment_id`, `request_id`, `message_id` |
| `managed_get_operation` | `run_id`, `runtime_token`, `assignment_id`, (`operation_id` or `request_id`), `output_cursor?`, `output_window_bytes?`, `yield_time_ms?`, `max_output_tokens?`, `wait_until?`, `trace_id?`, `output_find?`, `output_find_mode?`, `output_find_context?` |

### Дополнение Configure · 6 имён

| Имя | Поля запроса |
|---|---|
| `managed_exec_command` | `run_id`, `runtime_token`, `assignment_id`, `owner_message_id`, `cmd`, `workdir?`, `shell?`, `login?`, `tty?`, `pipe_input?`, `cols?`, `rows?`, `yield_time_ms?`, `timeout_ms?`, `max_output_tokens?`, `request_id?`, `output_cursor?`, `output_window_bytes?` |
| `managed_write_stdin` | `run_id`, `runtime_token`, `assignment_id`, `session_id`, `chars`, `yield_time_ms?`, `max_output_tokens?`, `output_cursor?`, `output_window_bytes?` |
| `managed_apply_patch` | `run_id`, `runtime_token`, `assignment_id`, `patch`, `owner_message_id`, `yield_time_ms?`, `request_id?` |
| `managed_read_file` | `run_id`, `runtime_token`, `assignment_id`, (`path`, `offset?`, `limit?`) or `files?`, `request_id?` |
| `managed_list_dir` | `run_id`, `runtime_token`, `assignment_id`, `path?`, `offset?`, `limit?`, `request_id?` |
| `managed_view_image` | `run_id`, `runtime_token`, `assignment_id`, `path` or `message_id`, `request_id?` (path only) |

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
| `managed_admin_action` | `action`, `parameters` (актуальный локальный административный маршрут без подписи и гранта) |
| `managed_control_events` | `controller_token?`, `run_id?`, `runtime_token?`, `after_seq?`, `wait_ms?` |
| `managed_control_feedback` | `request_id`, `revision`, `outcome`, `detail`, `controller_token?`, `run_id?`, `runtime_token?` |
| `managed_control_handoff` | `controller_token`, `request_id` |
| `managed_session_change_status` | `request_id`, `change_invitation` |
| `managed_session_change_feedback` | `request_id`, `change_invitation`, `revision`, `change_outcome`, `change_reason?` |
| `managed_complete_session_change` | `request_id`, `change_invitation`, `revision`, `old_run_id`, `previous`, `old_assignment_id?`, `old_chat_id?` |
| `managed_decline_launch` | `run_id`, `invitation` |
| `managed_update_stop` | `run_id`, `invitation`, `disposition` |
| `managed_wait_leader` | `run_id`, `runtime_token`, `assignment_id`, `after_seq?`, `wait_ms?` |
| `managed_propose_allocation` | `run_id`, `runtime_token`, `assignment_id`, `request_id`, `proposal_kind`, `detail` |
| `managed_read_leader_advice` | `controller_token`, `after_seq?` |

### Публичная поверхность MCP

Публичный Agent Chat MCP предоставляет managed-инструменты и read_chat_skill. Старая fixed-chat поверхность снята, сохранённая история не удаляется. Текущий список берите из MCP tools/list; Configure дополнительно ограничивает профиль Codex.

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

### Typed search: scoped alternative to shell rg

`managed_search_files` keeps its default path/literal/case-insensitive search.
For source text set `scope="text"`; choose `pattern_mode="literal"|"regex"`,
`case_sensitive`, `include` and `exclude` glob arrays, and up to five lines of
`before` / `after` context. `mode="matches"|"files"|"count"|"statistics"`
selects matching lines or per-file line counts; page statistics are always
reported. Line numbers and `byte_column` are one-based; the snippet surrounds
the first match. A match count counts matching lines, not each occurrence.

Read `search.next_cursor`, if present, with the same query, options and area
until it is null. The cursor is signed by this server process and bound to the
assignment, root, options, and directory manifest. A stale/foreign cursor fails
rather than restarting silently. Its lifetime is fifteen minutes; it is not an
access grant. Each page re-enumerates the authorized tree and reopens only
verified regular files through checked handles. File metadata changes invalidate
continuations; changes that restore identical file metadata are not guaranteed
detectable. Read authorization is checked on each call and during traversal.

Scan/page limits are independent: 80,000 visited entries, depth 64, 16 MiB per
file, 1 MiB per line, 250,000 lines per file, 32 MiB raw scan per page, 28 KiB
serialized match records, about eight seconds for traversal/scan checkpoints.
A hard manifest-budget failure cannot resume because the complete traversal
identity was not built; narrow the query area. `complete=false` and
`stop_reasons` distinguish page continuation, unscanned limits and read errors;
binary/non-UTF-8, protected paths, links and ignored entries have separate
counters. Counts are page-local, not an asserted total before completion.

The offline dependency set includes regex but not ripgrep's ignore/globset/
grep crates, so this is not a full ripgrep clone. Local `.gitignore` supports
common wildcard, directory, anchored and negation patterns; escaped patterns
and oversized rule sets report incomplete. Global git excludes, inherited rules
above a selected subdirectory and all gitignore corner cases are not supported.
`include_ignored` does not bypass the protected-path boundary. For normal
repository exploration use shell rg when appropriate; this remains a scoped,
shell-free alternative.

The local owner may select a 10, 30, 60, 120 or 240 minute command limit, or Unlimited, in a chat Access menu. Application Access settings apply these defaults only to new conversations. Omitting `timeout_ms` uses that chat's actual setting (30 minutes for an unconfigured chat). `shell_execution.timeout_unlimited:true` and a null `max_timeout_ms` mean no local command timer; cancellation, host policy, session and steering checks remain. Explicit finite durations must fit any finite chat ceiling. Code Mode cells retain their independent 5-minute lifetime: an already dispatched command may continue after cell expiry. Keep its stable request_id or operation_id and observe with standalone `managed_get_operation`. `managed_get_operation(request_id=...)` resolves existing accepted work without replay. Settled commands support `output_find` (UTF-8, max 256 bytes), `output_find_mode="literal"|"regex"` (literal default), and `output_find_context` (bounded lines, up to 5; at most 8 KiB raw across contexts). Matches return original stream byte offsets and explicit capture/match completeness. Example: `managed_get_operation({operation_id:42, output_find:"FAILED|error", output_find_mode:"regex", output_find_context:5})`. This search does not change the page cursor.

### T8 — native Rust semantic navigation (optional)

For a Rust workspace whose root contains Cargo.toml, batch 1–8 independent semantic
queries in one `managed_lsp` request, with the current exact verified
owner instruction's `owner_message_id`. Use the session-bound MCP route, e.g.:

```json
{"server":"rust-analyzer","owner_message_id":42,"queries":[
  {"kind":"definition","path":"src/lib.rs","line":12,"column_utf16":7},
  {"kind":"references","path":"src/lib.rs","line":12,"column_utf16":7},
  {"kind":"workspace_symbols","query":"Widget"}
],"yield_time_ms":1000,"timeout_ms":60000}
```

Position queries require all three fields: `path`, `line`, `column_utf16` (never `column`). Coordinates are zero-based, UTF-16 code units (not UTF-8 byte columns);
input positions splitting surrogate pairs are rejected. Also supported:
`implementation`, `hover`, `diagnostics` (path, no position), `incoming_calls`,
and `outgoing_calls`. Results carry workspace-relative path/range, omitted count
and per-query status. Diagnostic availability is explicit; a missing publication
does not mean the file has no errors. Diagnostics are analyzer-native only, with `compiler_check=false`; an empty native result is partial, not a clean compiler verdict. No rename or arbitrary LSP method is
accepted, and analyzer-requested edits are rejected.

**References pagination.** A references query supports optional `path_prefix`
(exact project-relative file or directory segment prefix, case-sensitive,
forward slashes, no glob) and `limit` (1–64; default 64). Example:
`{"kind":"references","path":"src/lib.rs","line":12,"column_utf16":7,"path_prefix":"src","limit":40}`.
Results are unique and ordered by path and numeric source range. Continue with
the same arguments and the returned opaque `next_cursor` as `cursor` using a
new request_id; never increment an offset manually. Each page reruns the
authorized semantic request and checks the query document, filter, graph
fingerprint when available, complete normalized visible result, and exact
lease authority. If changed, the continuation returns `status:"stale_cursor"`
with no items; restart without a cursor. Cursor state is not persisted across
application restart and does not grant access. This is not an immutable
workspace snapshot.

`matched_visible` counts unique checked/filter-matching locations available in
the bounded scan; `returned` and `remaining_visible` describe the page;
`page_complete` means no further visible pages, not necessarily exhaustive
analysis. `available_complete` indicates no omitted/outside/oversized/unscanned
locations in the available analyzer result, while `complete` also requires the
last page and a backend that can claim the analyzed scope. Clangd retains
`complete:false` when background indexing is disabled. Counters distinguish
filtered, duplicate, invalid/outside, oversized and unscanned locations.
The native frame is capped at 4 MiB, references scan at 8192 analyzer locations,
each page at 64 entries and 8 KiB serialized items. If the analyzer exceeds
the scan bound, narrow the request or report incompleteness; the scan cap
cannot be overcome by additional cursors. The same contract applies in
`tools.lsp` nested Code Mode.


This is a Full-only host effect, not a read-only shortcut. It inherits the
existing verified owner-task gate, workspace/assignment/epoch checks, scheduler,
steering fencing and native process containment/cancellation. Restricted is
rejected rather than launching a host process. The language server is an installed supported executable, never an arbitrary caller-supplied command; no automatic installation. For rust-analyzer, Cargo is configured
offline; build scripts, proc macros, and background checks disabled by default.
Full is not an OS filesystem sandbox: Cargo configuration and external tooling
may still have effects according to the host's granted profile. Navigation
returns only checked workspace-relative locations, never raw LSP traffic or
outside file URIs. The query scope excludes target, vendor, vendor-rune,
rune_candidates, .git, evidence and node_modules; dependency or generated source
navigation is consequently limited.

Each batch opens current UTF-8 documents (256 KiB/document), waits for a new
Rust analyzer's quiescent index (clangd issues document AST queries), and rechecks input file bytes before delivery. Under
the same exact authorized run/assignment/session/owner task/profile/epoch, an idle analyzer may be reused across separate MCP operations: document
edits use full-text didChange with incremented versions, while bounded Cargo
manifest/lock/config/toolchain fingerprints trigger a cold restart. Automatic
Cargo reload for rust-analyzer is allowed only during an active, authorized cold bootstrap while
the analyzer builds its actual crate graph. Before any idle lease, the native
client requires an observed configuration reply and verifies disabled
autoreload through an internal analyzer status check; otherwise it stops the job
and returns a one-shot result, not a purported warm session. Compiler checks,
build scripts and proc macros remain disabled. Unknown host effects evict the idle resource; bounded typed source patches do
not. There are at most four idle sessions globally, max 60s idle and max 5min age; a
250ms lease watchdog kills/revokes it when authority or app lifecycle changes.
A warm response reports cold_start=false, analyzer_instance and document_versions. Clangd uses its own installed C/C++ adapter with background indexing, local configuration and clang-tidy disabled; results such as open-document references can be incomplete. No arbitrary executable, custom LSP methods or edit application are accepted. Public operation results expose the structured payload as `lsp`.
Concurrent changes to unobserved files may require a new batch; server watching
does not establish an immutable whole-project snapshot. Use the existing
operation_id to wait on cold indexing; do not re-execute on a short deadline.

Navigation timing fields: `index_ready_ms` is the elapsed batch interval before semantic queries (including as applicable initial graph indexing, or warm preflight); `elapsed_ms` ends with semantic/configuration handling; `graph_fingerprint_before_ms` and `graph_fingerprint_after_ms` measure the bounded manifest scans separately, and `operation_elapsed_ms` includes the final graph/admission fence before parking or teardown. None is a host/model RTT. `autoreload_disabled_confirmed` is required for warm retention; `cache_retained` and `cache_reason` explain the lifecycle result.
