//! Desktop UI only. Never feed message text, paths or MCP payloads to this catalog.
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum UiLanguage {
    English,
    Russian,
}
impl UiLanguage {
    pub(super) fn with_default(value:Option<&str>,detected:&str)->Self {
        match value {
            Some("ru")=>Self::Russian,
            Some("en")=>Self::English,
            _ if detected=="ru"=>Self::Russian,
            _=>Self::English,
        }
    }
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Russian => "ru",
        }
    }
}
thread_local! { static CURRENT:Cell<UiLanguage>=const {Cell::new(UiLanguage::English)}; }
pub(super) struct Scope(UiLanguage);
impl Drop for Scope {
    fn drop(&mut self) {
        CURRENT.set(self.0);
    }
}
pub(super) fn enter(language: UiLanguage) -> Scope {
    Scope(CURRENT.replace(language))
}
pub(super) fn tr(text: &str) -> &str {
    if CURRENT.get() == UiLanguage::English {
        return text;
    }
    match text {
        "Typed file tools stay inside the workspace. Optional host commands run as your OS user and require separate authorization." => "Файловые инструменты работают внутри рабочей папки. Для команд с правами пользователя ОС требуется отдельный допуск.",
        "History only" => "Только история",
        "This conversation uses a retired connection; its history is still available." => "Подключение для этой беседы больше не поддерживается, история сохранена.",
        "Working for" => "\u{0420}\u{0430}\u{0431}\u{043e}\u{0442}\u{0430}\u{0435}\u{0442}",
        "Worked for" => "\u{0420}\u{0430}\u{0431}\u{043e}\u{0442}\u{0430}\u{043b}",
        "Expand agent activity" => "Показать ход работы",
        "Collapse agent activity" => "Скрыть ход работы",
        "Agent activity failed" => "Работа прервана ошибкой",
        "Agent activity cancelled" => "Работа отменена",
        "Agent disconnected without a final reply" => "Агент отключился без итогового ответа",
        "Agent finished without a final reply" => "Агент завершил работу без итогового ответа",
        "Task plan" => "План работы",
        "Newer instruction" => "Есть новое указание",
        "Task finished" => "Задание завершено",
        "Assignment ended" => "Назначение завершено",
        "Completed" => "Готово",
        "In progress" => "В работе",
        "Pending" => "Ожидает",
        "Hide plan" => "Свернуть план",
        "Show plan" => "Показать план",
        "Close source" => "Закрыть исходник",
        "Compiler diagnostics" => "Диагностика компилятора",
        "Cancel queued" => "Отменить в очереди",
        "Stop cell" => "Остановить сценарий",
        "Stop operation" => "Остановить операцию",
        "Stop the script without rolling back already dispatched work." => "Остановить сценарий без отката уже запущенной работы.",
        "Request stop of this owned process tree; effects are not rolled back." => "Запросить остановку своего дерева процессов без отката изменений.",
        "Terminal output (combined)" => "Вывод терминала (общий)",
        "Arguments" => "Аргументы",
        "Directory" => "Папка",
        "Copy reply" => "Скопировать ответ",
        "Copy" => "Копировать",
        "Failed" => "Ошибка",
        "Declined" => "Отклонено",
        "Expired" => "Истекло",
        "Cancelled" => "Отменено",
        "Interrupted" => "Прервано",
        "Invalid" => "Некорректно",
        "External MCP payload omitted from the timeline." => "Данные стороннего MCP не показываются в журнале.",
        "Script output" => "Вывод сценария",
        "Result" => "Результат",
        "Waiting for output" => "Ожидание вывода",
        "Collapse tool calls" => "Свернуть вызовы",
        "Expand tool calls" => "Развернуть вызовы",
        "call" => "вызов",
        "calls-few" => "вызова",
        "calls" => "вызовов",
        "issue" => "ошибка",
        "issues-few" => "ошибки",
        "issues" => "ошибок",
        "Agent Chat tool calls. Expand to see their results." => "Вызовы инструментов Agent Chat. Разверните, чтобы увидеть результаты.",
        "Input / Command" => "Вход / Команда",
        "Copy command" => "Копировать команду",
        "Output" => "Вывод",
        "Copy output" => "Копировать вывод",
        "Standard output" => "Стандартный вывод",
        "Standard error" => "Ошибки (stderr)",
        "Previous page" => "Назад",
        "Next page" => "Дальше",
        "Some output was not retained" => "Часть вывода не сохранена",
        "Collapse output" => "Свернуть вывод",
        "Expand output" => "Развернуть вывод",
        "Not run" => "Не запускалось",
        "Folder not found in this workspace" => "Папка не найдена в рабочей области",
        "Not started: a new instruction arrived" => "Не запущено: пришло новое указание",
        "Interrupted by a new instruction" => "Прервано новым указанием",
        "Operation interrupted" => "Операция прервана",
        "Operation cancelled; previous effects are not undone" => "Отменено. Уже внесённые изменения не отменены",
        "Operation did not start" => "Операция не запускалась",
        "Outcome unknown; do not retry automatically" => "Исход неизвестен. Не повторяйте автоматически",
        "External payload is not shown" => "Данные внешнего MCP не показываются",
        "No visible entries in this folder" => "В папке нет доступных записей",
        "Finished without output" => "Выполнено без вывода",
        "Waiting to run" => "Ожидает запуска",
        "Captured output available to copy" => "Записанный вывод можно скопировать",
        "Tool failed" => "Ошибка инструмента",
        "No recorded result" => "Результат не записан",
        "Copy captured output; mixed streams and binary data keep their encoding." => "Копирует записанный вывод с сохранением потоков и формата двоичных данных.",
        "No captured output to copy." => "Нет сохранённого вывода для копирования.",
        "No output" => "Нет вывода",
        "Agent sessions" => "Сессии агентов",
        "Agents" => "Агенты",
        "Agent session" => "Сессия агента",
        "No conversation" => "Нет чата",
        "Conversation" => "Чат",
        "Open chats" => "Открыть чаты",
        "New chat" => "Новый чат",
        "Chats" => "Чаты",
        "Projects" => "Проекты",
        "Archived chats" => "Архив",
        "Back to chats" => "Назад к чатам",
        "Chat actions" => "Действия чата",
        "Current chat actions" => "Действия текущего чата",
        "Chat list actions" => "Действия списка чатов",
        "Find a chat by title" => "Найти чат",
        "Close chat filter" => "Закрыть фильтр",
        "Filter chat titles" => "Фильтр по чатам",
        "Filter chats" => "Поиск по чатам",
        "No matching chats" => "Ничего не найдено",
        "Close chats" => "Закрыть чаты",
        "Search this chat" => "Искать в этом чате",
        "Search conversation" => "Поиск в чате",
        "Close search" => "Закрыть поиск",
        "Find" => "Найти",
        "No matches in this conversation" => "В этом чате ничего не найдено",
        "Search result" => "Результат поиска",
        "Rename chat…" => "Переименовать…",
        "Archive chat…" => "Архивировать…",
        "Restore archived chat…" => "Вернуть из архива…",
        "Delete chat…" => "Удалить чат…",
        "Rename conversation" => "Переименование чата",
        "New conversation" => "Новый чат",
        "Create conversation" => "Создать чат",
        "Save" => "Сохранить",
        "Title" => "Название",
        "Conversation title" => "Название чата",
        "e.g. CFMD · Memory audit" => "Например, анализ памяти",
        "The conversation and its files stay here when an agent leaves." => {
            "Чат и его файлы сохраняются, когда агент уходит."
        }
        "Main is pinned and cannot be deleted." => "Главный чат нельзя удалить.",
        "Archive conversation" => "Архивирование чата",
        "Restore archived conversation" => "Восстановление чата из архива",
        "Archive" => "Архивировать",
        "Restore chat" => "Вернуть чат",
        "History and files stay available in Archived chats. Sending is disabled in the archive." => {
            "История и файлы останутся в архиве. В архивный чат нельзя отправлять сообщения."
        }
        "This brings the chat back to the main list. It does not launch or restore an agent session." => {
            "Чат вернётся в список. Сессия агента не запустится и не восстановится."
        }
        "Keep the conversation and its files" => "Сохранить чат и его файлы",
        "Release the worker or cancel its request first" => {
            "Сначала освободите агента или отмените запрос"
        }
        "Delete local history only after confirmation" => {
            "Удаляет локальную историю только после подтверждения"
        }
        "Delete conversation" => "Удаление чата",
        "This deletes Main's local history and replaces it with an empty Main. It does not stop any host." => "История главного чата будет удалена, на его месте появится новый пустой чат. Сессии агентов не остановятся.",
        "This chat still has an assignment or pending operation, or has already been deleted. Finish the task or cancel the request and try again." => "Чат занят задачей или запросом либо уже удалён. Дождитесь завершения работы или отмените запрос и попробуйте снова.",
        "This chat no longer exists." => "Этого чата больше нет.",
        "The Leader chat is reserved and cannot be deleted." => "Чат руководителя закреплён и не удаляется.",
        "Choose a regular managed chat for this Worker." => "Выберите обычный чат для этого рабочего.",
        "This Worker is no longer in the pool. Choose another Worker; your draft is kept." => "Этого рабочего больше нет в списке. Выберите другого. Черновик сохранён.",
        "The Leader can only receive messages in its dedicated chat." => "Руководителю можно писать только в его чате.",
        "This Worker has a session change pending. Wait for it or choose another Worker; your draft is kept." => "У рабочего ожидается смена сессии. Дождитесь её завершения или выберите другого. Черновик сохранён.",
        "This Worker is not currently connected. Restore it or choose another Worker; your draft is kept." => "Рабочий сейчас не подключён. Восстановите его или выберите другого. Черновик сохранён.",
        "This Worker is handling another chat. Wait for its task to finish or choose another Worker; your draft is kept." => "Рабочий занят в другом чате. Дождитесь завершения задачи или выберите другого. Черновик сохранён.",
        "This Worker reached its idle limit. Restore it or choose another Worker; your draft is kept." => "Время ожидания рабочего истекло. Восстановите его или выберите другого. Черновик сохранён.",
        "This chat is already assigned or awaiting a launch" => "У чата уже есть рабочий или ожидается запуск.",
        "Choose an unarchived managed conversation" => "Выберите чат, который не находится в архиве.",
        "Delete permanently" => "Удалить навсегда",
        "This deletes the local messages and attachments. It does not stop any host. Session audit metadata can remain." => {
            "Локальные сообщения и вложения будут удалены. Хост не остановится. Записи о действиях могут сохраниться."
        }
        "Cancel" => "Отмена",
        "Close" => "Закрыть",
        "Restore session" => "Восстановление сессии",
        "Restore session…" => "Восстановить сессию…",
        "Reset session" => "Сброс сессии",
        "Reset session…" => "Сбросить сессию…",
        "Request reset" => "Запросить сброс",
        "Request restore" => "Запросить восстановление",
        "Dot must settle the old host session before creating a fresh connection." => {
            "Dot должен проверить состояние прежней сессии, прежде чем создавать новое подключение."
        }
        "History and files stay in the chat. The new connection will not resume the old model's context." => {
            "История и файлы останутся в чате. Новое подключение не восстановит прежний контекст модели."
        }
        "Request a host stop" => "Запрос на остановку",
        "Request stop via Dot…" => "Запросить остановку через Dot…",
        "Queue stop request" => "Поставить запрос в очередь",
        "Dot must identify and stop the specific host session." => {
            "Dot должен определить и остановить именно эту сессию."
        }
        "This records your request. The slot stays occupied while the outcome is unknown." => {
            "Запрос сохранится. Слот останется занятым, пока нет результата."
        }
        "View stop request…" => "Открыть запрос на остановку…",
        "View launch request…" => "Открыть запрос на запуск…",
        "Session details" => "Сведения о сессии",
        "Restore this session" => "Восстановить сессию",
        "Reset this session" => "Сбросить сессию",
        "Waiting for replacement connection" => "Ожидается подключение нового сеанса",
        "Session change cancelled" => "Смена сессии отменена",
        "Change cancelled; verify host" => "Смена отменена: проверьте хост",
        "The session-change request has already changed. Refresh its status." => "Запрос на смену сессии уже изменился. Проверьте текущий статус.",
        "The replacement already changed. Refresh its status." => "Новый сеанс уже изменился. Проверьте текущий статус.",
        "The replacement is no longer waiting to connect" => "Новый сеанс больше не ожидает подключения",
        "Use the existing session-change request to refresh this replacement connection." => "Обновите код подключения в существующем запросе на смену сессии.",
        "Request cancelled locally. The replacement slot stays reserved; no host was stopped." => "Запрос отменён локально. Слот нового сеанса остаётся занят; хост не остановлен.",
        "Request cancelled. No host was stopped." => "Запрос отменён. Хост не остановлен.",
        "The replacement slot stays reserved until its host status is verified." => "Слот нового сеанса остаётся занят до проверки состояния хоста.",
        "Send a connection code only to this same replacement. Do not start another agent." => "Отправьте код только тому же новому агенту. Не запускайте ещё одного.",
        "Send the private code to Dot or your Leader. Only the code expires, not the request." => "Отправьте приватный код в Dot или руководителю. Истекает только код, не запрос.",
        "The request stays open. Use the private code if the Leader does not pick it up." => "Запрос остаётся активным. Используйте приватный код, если руководитель его не подхватил.",
        "Copy connection code" => "Скопировать код подключения",
        "Refresh and copy connection code" => "Обновить код подключения",
        "Copy private code" => "Скопировать приватный код",
        "Refresh and copy private code" => "Обновить приватный код",
        "The code expired. The request is still open." => "Код истёк. Запрос всё ещё активен.",
        "Cancel session-change request" => "Отменить запрос",
        "Cancel the local request and revoke its code. The replacement slot stays reserved; this never stops the host." => "Отменяет локальный запрос и отзывает код. Слот нового сеанса остаётся занят; хост не остановится.",
        "Cancel only this request and revoke its code. The existing session and history stay unchanged." => "Отменяет только этот запрос и отзывает код. Текущая сессия и история сохранятся.",
        "Cannot recover the previous assignment; cancel this request and retry" => "Не удалось восстановить старое назначение. Отмените этот запрос и повторите.",
        "Cannot recover a unique assignment for this older request; cancel it and retry" => "Не удалось однозначно определить назначение старого запроса. Отмените его и повторите.",
        "Original free run is ambiguous; cancel the older request and retry" => "Не удалось точно определить старый свободный сеанс. Отмените запрос и повторите.",
        "The old local session changed; no other slot or host can be substituted" => "Старая локальная сессия изменилась. Другой слот или хост подставлять нельзя.",
        "The old assignment or intended chat changed; start a new exact request" => "Старое назначение или чат изменились. Отмените этот запрос и создайте новый.",
        "Cancel the active session-change request before freeing this slot." => "Сначала отмените активный запрос на смену сессии.",
        "Session change requested" => "Смена сессии запрошена",
        "Session change accepted" => "Смена сессии принята",
        "Session change failed" => "Не удалось сменить сессию",
        "Session change refused" => "Смена сессии отклонена",
        "Send the private request to Dot or your Leader." => "Отправьте приватный запрос Dot или руководителю.",
        "Private session request copied. Not sent." => "Приватный запрос скопирован, но не отправлен.",
        "Manual fallback if the Leader does not pick up the request." => "На случай, если руководитель не заберёт запрос.",
        "Reset requests a fresh session. The conversation history stays." => "Сброс запрашивает новую сессию. История чата сохранится.",
        "Close details" => "Закрыть сведения",
        "Recent activity" => "Недавняя активность",
        "Go to chat" => "Перейти в чат",
        "Release from chat" => "Освободить агента",
        "Keep chat history; make this Worker available" => "Сохранить историю и освободить агента",
        "Release local slot" => "Освободить локальный слот",
        "Free slot" => "Освободить слот",
        "Free locally only" => "Освободить только локально",
        "This frees the local slot only; it never stops the host." =>
            "Освобождает только локальный слот и не останавливает агента на хосте.",
        "Cancel the pending launch and revoke its invitation. Chat history stays." =>
            "Запрос запуска и приглашение будут отменены. История чата сохранится.",
        "The host may still be running. This revokes local access and invitations only; chat history stays. Verify the old host before starting another." =>
            "Агент на хосте может ещё работать. Отзовутся только локальный доступ и приглашения, история сохранится. Перед новым запуском проверьте состояние прежнего агента.",
        "The host may still be running. Confirm local-only release or verify that the host ended." =>
            "Агент на хосте может ещё работать. Подтвердите локальное освобождение или проверьте, что агент завершился.",
        "Release local slot…" => "Освободить локальный слот…",
        "Cancel request…" => "Отменить запрос…",
        "This action revokes Agent Chat access. It does not stop a running host agent." => {
            "Доступ к Agent Chat будет отозван. Агент на хосте не остановится."
        }
        "The conversation and audit stay on this device. Stop the host separately through Dot if it is still running." => {
            "Чат и журнал останутся на этом устройстве. Если хост ещё работает, его нужно остановить через Dot."
        }
        "Launch worker…" => "Запустить агента…",
        "Launch a worker" => "Запустить агента",
        "Request worker launch" => "Запрос на запуск агента",
        "Queue request" => "Поставить запрос в очередь",
        "WORKER MODEL" => "Модель агента",
        "Outside a conversation" => "Вне чата",
        "Dot decides whether to launch. A Worker has 20 minutes idle before its first task and 15 minutes after explicit task completion. Active work does not run on an idle timer." => {
            "Решение о запуске принимает Dot. Агент ждёт первую задачу 20 минут, а после явного завершения задачи — 15 минут. Во время работы таймер простоя не идёт."
        }
        "Copy launch handoff" => "Скопировать запрос на запуск",
        "Copy stop handoff" => "Скопировать запрос на остановку",
        "Copy request reference" => "Скопировать ссылку на запрос",
        "No agents connected or requested yet." => "Пока нет подключённых агентов или запросов.",
        "Locally occupied slots. Platform quota is not available." => {
            "Занятые слоты в приложении. Квота платформы недоступна."
        }
        "Close agent panel" => "Закрыть панель агентов",
        "App language" => "Язык приложения",
        "Copy local MCP address" => "Скопировать локальный адрес MCP",
        "Local MCP address copied." => "Локальный адрес MCP скопирован.",
        "Choose agent" => "Выбрать агента",
        "Choose a subagent" => "Выбор агента",
        "Select an available Worker or request a new one" => {
            "Выберите свободного агента или запросите запуск нового"
        }
        "No occupied slots" => "Нет занятых слотов",
        "Manage current worker…" => "Управлять текущим агентом…",
        "Use this worker for the draft" => "Отправлять черновик этому агенту",
        "Confirm this recipient for the existing draft" => {
            "Подтвердите получателя текущего черновика"
        }
        "Archived" => "В архиве",
        "History is still searchable." => "Поиск по истории доступен.",
        "Legacy MCP" => "Старый MCP",
        "This conversation has a fixed legacy connection." => {
            "Этот чат привязан к прежнему подключению MCP."
        }
        "Disconnect legacy MCP" => "Отключить старый MCP",
        "No agent" => "Нет агента",
        "No chat" => "Вне чата",
        "In chat" => "В чате",
        "Message from Dot. Not signed by the owner." => "Сообщение от Dot. Не подписано владельцем.",
        "Private handoff: one exact Worker; with a selected chat, Dot gets 15 minutes of pool status and that chat history." => "Приватный запрос для одного агента. Если выбран чат, Dot сможет 15 минут читать его историю и состояние слотов.",
        "Dot public-key fingerprint (SHA-256)" => "Отпечаток открытого ключа Dot (SHA-256)",
        "Dot requests access to Agent Chat" => "Dot запрашивает доступ к Agent Chat",
        "Selected chat:" => "Выбранный чат:",
        "Select a regular Agent Chat conversation to approve." => "Выберите обычный чат Agent Chat, чтобы разрешить доступ.",
        "Workspace:" => "Рабочая папка:",
        "No workspace is available in this chat." => "В этом чате нет рабочей папки.",
        "Dot can see device-wide availability and counts, read this chat's visible transcript, and send separately signed messages. It can request a Worker reservation, restore or stop through existing host controls." => "Dot сможет видеть общую доступность и счётчики, читать видимую историю этого чата и отправлять сообщения со своей подписью. Он сможет запросить резервирование, восстановление или остановку агента через действующие средства хоста.",
        "This does not authorize file changes, shell commands, or new host permissions." => "Это не разрешает менять файлы, запускать команды оболочки или получать новые права на хосте.",
        "Multiple Dot requests are pending. Configure will not approve an ambiguous request." => "Ожидают несколько запросов Dot. Кнопка «Настроить» не одобрит неоднозначный запрос.",
        "Configure will approve this Dot for the selected chat. Click only if the fingerprint exactly matches the one from your intended Dot in your private conversation." => "Кнопка «Настроить» разрешит этому Dot доступ к выбранному чату. Нажмите только если отпечаток точно совпадает с тем, который нужный Dot прислал вам в личном чате.",
        "The Dot access request changed. Check the fingerprint and chat before configuring." => "Запрос доступа Dot изменился. Перед настройкой проверьте отпечаток и чат.",
        "Agent Chat entry saved in Codex config" => "Agent Chat записан в настройки Codex",
        "An MCP client identifying itself as Codex initialized this Agent Chat instance. The active Codex tool catalog is not verified." => "MCP-клиент, назвавшийся Codex, подключился к этому экземпляру Agent Chat. Загрузка списка инструментов Codex не подтверждена.",
        "No recent Codex-reported MCP handshake for this instance. Reload MCP in the Codex session if needed." => "Недавнего MCP-подключения Codex к этому экземпляру не видно. При необходимости перезагрузите MCP в сессии Codex.",
        "Dot access not set up for this chat." => "Доступ Dot для этого чата не настроен.",
        "Reload MCP in an already open Codex session to apply the updated settings." => "Если сессия Codex уже открыта, перезагрузите MCP в ней для применения настроек.",
        "Dot access active for this chat." => "Доступ Dot к этому чату активен.",
        "Could not read the Codex config file. Check CODEX_HOME and file permissions. Nothing was written." => "Не удалось прочитать конфиг Codex. Проверьте CODEX_HOME и доступ к файлу. Изменения не записаны.",
        "Could not safely update the Codex config file. Check file permissions or concurrent edits, then Verify." => "Не удалось безопасно обновить конфиг Codex. Проверьте доступ и параллельные правки, затем нажмите «Проверить».",
        "The Codex config has a conflicting Agent Chat entry, unsupported TOML, or a redirected file. It was left unchanged." => "В конфиге Codex конфликт записи Agent Chat, неподдерживаемый TOML или перенаправление файла. Конфиг не изменён.",
        "Retrying the Codex settings check without another approval." => "Проверка настроек Codex повторится без дополнительного подтверждения.",
        "MCP tools" => "инструментов MCP",
        "Configure also approves the displayed Dot fingerprint for this chat." => "Настройка также разрешит доступ указанному Dot к этому чату.",
        "This key stays linked to this chat until revoked. Only Dot can renew its one-hour access." => "Ключ привязан к этому чату до отзыва. Только Dot может обновить часовой доступ.",
        "Jump to latest message" => "К последнему сообщению",
        "Worker" => "Агент",
        "Leader" => "Руководитель",
        "Leader · no chat" => "Руководитель · вне чата",
        "Legacy · fixed chat" => "Старый MCP · закреплённый чат",
        "Current worker" => "Текущий агент",
        "Busy" => "Занят",
        "Inactive" => "Неактивен",
        "Available" => "Свободен",
        "Unavailable" => "Недоступен",
        "Working" => "Работает",
        "Waiting to be read" => "Ждёт чтения",
        "Idle" => "Ожидает задачи",
        "Also listening for messages" => "Также слушает входящие",
        "Executing a command" => "Выполняет команду",
        "Reading files" => "Читает файлы",
        "Listing the folder" => "Смотрит папку",
        "Applying a patch" => "Применяет патч",
        "Viewing an image" => "Смотрит изображение",
        "Calling an MCP tool" => "Вызывает MCP-инструмент",
        "Running Code Mode" => "Выполняет Code Mode",
        "Running a tool" => "Выполняет инструмент",
        "Available · listening" => "Свободен · слушает",
        "Host status not verified" => "Состояние хоста не подтверждено",
        "Acknowledged task open; idle timer paused" => "Задание принято, таймер простоя на паузе",
        "Waiting for the worker to acknowledge queued work" => "Ждём, пока рабочий подтвердит получение сообщения",
        "No recent host contact. Wait for reconnect or request Restore; queued messages are not delivered." => "Нет свежего контакта с хостом. Дождитесь подключения или запросите восстановление. Сообщения в очереди ещё не доставлены.",
        "Listening" => "Слушает",
        "Listening · legacy" => "Слушает · старый MCP",
        "Legacy connection" => "Старое подключение",
        "No recent signal · legacy" => "Нет свежего сигнала · старый MCP",
        "Controller channel ready" => "Канал контроллера готов",
        "No recent signal" => "Нет свежего сигнала",
        "Launch pending" => "Запуск ожидается",
        "Accepted · not connected" => "Принято · не подключено",
        "Awaiting Dot · session change" => "Смена сессии · ждёт Dot",
        "Connection expired" => "Подключение истекло",
        "Reading project" => "Читает проект",
        "Stop requested" => "Запрошена остановка",
        "Stop accepted · awaiting host" => "Остановка принята · ждёт хост",
        "Launch" => "Запуск",
        "Reset" => "Сброс",
        "Restore" => "Восстановление",
        "Stop" => "Остановка",
        "Request" => "Запрос",
        "Accepted" => "Принято",
        "Refused" => "Отклонено",
        "Error" => "Ошибка",
        "Confirmed" => "Подтверждено",
        "Unknown" => "Неизвестно",
        "Dot activity" => "Действия Dot",
        "Host not confirmed stopped" => "Остановка хоста не подтверждена",
        "Local project" => "Локальный проект",
        "No project" => "Без проекта",
        "The default working folder is the starting directory." => "Начальная папка выбрана по умолчанию.",
        "Commands start in the application working directory." => "Команды запускаются из рабочей папки приложения.",
        "Coding tools run as your OS user. Files outside this directory are accessible." => "Агент работает от имени вашего пользователя ОС и имеет доступ к файлам за пределами этой папки.",
        "Commands and patches have full host access. The project sets the starting directory." => "Командам и патчам доступна вся система с правами вашего пользователя. Проект задаёт начальную папку.",
        "Commands and patches are blocked. Reads remain available." => "Команды и патчи заблокированы. Чтение доступно.",
        "Agent Chat Codex configuration update available" => "Доступно обновление настроек Agent Chat для Codex",
        "Working folder" => "Рабочая папка",
        "No project selected. The managed file bridge uses the dedicated default workspace." =>
            "Проект не выбран. Файловые инструменты используют выделенную рабочую папку по умолчанию.",
        "No authorized working folder is available to the managed file bridge. Chat and signing still work." =>
            "Файловым инструментам не выдана рабочая папка. Чат и подпись работают.",
        "For another location, the agent needs an explicitly permitted platform workspace." =>
            "Для другой папки агенту нужен разрешённый доступ в рабочей среде платформы.",
        "Project" => "Проект",
        "Project and access" => "Проект и доступ",
        "Project directory" => "Папка проекта",
        "Set an optional project directory" => "Укажите папку проекта при необходимости",
        "Choose project directory" => "Выберите папку проекта",
        "Use default" => "Использовать по умолчанию",
        "Browse" => "Обзор",
        "Access" => "Доступ",
        "Activity" => "Активность",
        "Settings" => "Настройки",
        "Open agent pool" => "Открыть список агентов",
        "Write a message…" => "Напишите сообщение…",
        "Message the selected agent" => "Сообщение выбранному агенту",
        "Attach files" => "Прикрепить файлы",
        "Attach local paths · any file · drag files into chat" => {
            "Прикрепить пути к файлам · можно перетащить в чат"
        }
        "Preparing image…" => "Подготовка изображения…",
        "Send message" => "Отправить сообщение",
        "Send · Enter" => "Отправить · Enter",
        "Message signing" => "Подпись сообщений",
        "Windows Hello is not configured. Open app settings to connect it." => "Windows Hello не настроен. Подключите его в настройках приложения.",
        "Your Windows Hello authorization expired. Open app settings to renew it." => "Срок авторизации Windows Hello истёк. Подтвердите её снова в настройках приложения.",
        "Windows Hello is paired but not authorized for this app session." => "Windows Hello привязан, но не авторизован для текущего запуска приложения.",
        "Messages are unsigned. Open chat signing settings." => {
            "Сообщения не подписаны. Открыть настройки доверенного устройства."
        }
        "No messages yet" => "Сообщений пока нет",
        "Choose a worker in the composer to get started." => {
            "Чтобы начать, выберите агента в поле сообщения."
        }
        "New chats and local MCP sessions appear on the left." => {
            "Новые чаты и локальные сессии MCP появятся слева."
        }
        "Dismiss" => "Закрыть",
        "Latest" => "К последним",
        "Queued" => "В очереди",
        "Stopping" => "Останавливается",
        "Running" => "Выполняется",
        "Copy preview" => "Копировать вывод",
        "Delivered" => "Доставлено",
        "Read" => "Прочитано",
        "Returned to the agent. Signature verification and ACK are separate." => "Сообщение выдано агенту. Проверка подписи и подтверждение обработки — отдельно.",
        "Checking signature" => "Проверяется",
        "Verified" => "Проверено",
        "Not signed" => "Не подписано",
        "Verification failed" => "Проверка не пройдена",
        "Verification unavailable" => "Проверка недоступна",
        "Not verified" => "Не проверено",
        "Agent is independently checking the signature." => "Агент независимо проверяет подпись.",
        "Agent reported successful independent verification." => "Агент сообщил об успешной независимой проверке подписи.",
        "Signature status reported by this agent. It does not grant access." => "Агент сообщил статус проверки подписи. Это не меняет права доступа.",
        "Waiting for input" => "Ждёт сообщения",
        "Local tools active" => "Работают локальные инструменты",
        "MCP call active" => "Активен вызов MCP",
        "Session closed" => "Сессия закрыта",
        "No observed activity" => "Активность не наблюдается",
        "Writes paused" => "Запись приостановлена",
        "pending" => "ожидают",
        "A question or confirmation is waiting" => "Ожидается ответ или подтверждение",
        "Choose or confirm an available recipient before sending." => {
            "Выберите или подтвердите доступного получателя."
        }
        "No recent signal from this worker. Your message was not sent." => {
            "Нет свежего сигнала от агента. Сообщение не отправлено."
        }
        "The conversation's worker changed. No request was queued." => {
            "Агент в чате сменился. Запрос не поставлен в очередь."
        }
        "Recipient changed. Your message was not sent; choose the recipient again." => {
            "Получатель сменился. Сообщение не отправлено; выберите агента заново."
        }
        "Worker isn't available. It must be connected, recently active, and free." => {
            "Агент недоступен. Он должен быть подключён, недавно активен и свободен."
        }
        "This chat is Main, already deleted, or still has an assignment or pending operation" => {
            "Это главный чат, он уже удалён либо у него есть назначение или незавершённое действие."
        }
        "Release the assignment or cancel its pending request before archiving" => {
            "Сначала снимите назначение или отмените незавершённый запрос."
        }
        "Chat cannot be renamed" => "Этот чат нельзя переименовать.",
        "Chat cannot be archived" => "Этот чат нельзя архивировать.",
        "Enter a chat title (1-160 bytes)" => "Введите название чата (от 1 до 160 байт).",
        "Worker assigned. Previous messages were not sent." => {
            "Агент назначен. Предыдущие сообщения не отправлялись."
        }
        "Private handoff copied · expires in 15 min. It has not been sent." => {
            "Приватный запрос скопирован. Он действует 15 минут и не был отправлен."
        }
        "Private stop request copied. No host command was sent." => {
            "Приватный запрос скопирован. Команда хосту не отправлялась."
        }
        "Private controller setup copied. Dot will ask whether you want a Leader." => {
            "Настройки скопированы. Dot спросит, нужен ли Руководитель."
        }
        "Request queued. Copy the handoff and send it to Dot; no host was started." => {
            "Запрос поставлен в очередь. Скопируйте его для Dot. Хост ещё не запущен."
        }
        "Stop queued. Copy the handoff and send it to the controlling Dot." => {
            "Запрос на остановку в очереди. Скопируйте его для Dot."
        }
        "Request reference copied. No external action was taken." => {
            "Ссылка на запрос скопирована. Внешних действий не было."
        }
        "Agent is available. The chat and any undelivered messages were kept." => {
            "Агент свободен. Чат и недоставленные сообщения сохранены."
        }
        "Local slot released. No host session was stopped." => {
            "Локальный слот освобождён. Сессия на хосте не остановлена."
        }
        "No conversation selected." => "Чат не выбран.",
        "Enable restricted commands (Windows AppContainer)" => "Включить ограниченные команды (Windows AppContainer)",
        "Local commands: restricted Windows profile" => "Локальные команды: ограниченный профиль Windows",
        "Restricted commands use the app-owned folder and a Windows AppContainer." => "Ограниченные команды используют папку Agent Chat и изоляцию Windows AppContainer.",
        "Enable Full Access (signed owner only)" => "Включить полный доступ (только с подписью владельца)",
        "Local commands: Full Access (signed owner only)" => "Локальные команды: полный доступ (только с подписью владельца)",
        "Full Access runs commands with this Windows account's existing rights, without AppContainer. Only your current signed tasks can use it." => "Полный доступ выполняет команды с существующими правами учётной записи Windows, без AppContainer. Действует только для ваших актуальных подписанных задач.",
        "Full Access" => "Полный доступ",
        "Default. Commands stay in the app workspace." => "По умолчанию. Команды изолированы в рабочей папке приложения.",
        "Scoped file tools are available here. Restricted commands run only in the app workspace." => "Здесь доступны инструменты для файлов. Ограниченные команды работают только в папке приложения.",
        "The app workspace is unavailable. Check the local Agent Chat setup." => "Рабочая папка приложения недоступна. Проверьте настройки Agent Chat.",
        "Off" => "Выкл.",
        "Windows account rights. No AppContainer." => "Права учётной записи Windows. Без AppContainer.",
        "Configure grants the verified Dot app-wide Agent Chat administration. This does not grant OS or platform permissions." => "После настройки доверенный Dot администрирует Agent Chat. Это не выдаёт права ОС или платформы.",
        "Configure will approve this Dot as an Agent Chat administrator." => "Настройка назначит этого Dot администратором Agent Chat.",
        "Configure grants this verified Dot app-wide Agent Chat administration:" => "Настройка выдаст этому проверенному Dot права администратора Agent Chat:",
        "This key stays trusted until revoked. Only Dot can renew its one-hour access." => "Ключ остаётся доверенным до отзыва. Доступ на час продлевает сам Dot.",
        "Access level" => "Уровень доступа",
        "Restricted" => "Ограниченный",
        "Existing access" => "Прежний доступ",
        "App folder only. Windows AppContainer." => "Только папка приложения. Windows AppContainer.",
        "Windows account rights. Owner signature required." => "Права учётной записи Windows. Нужна подпись владельца.",
        "Project folders" => "Папки проекта",
        "Add folder" => "Добавить папку",
        "Open folder" => "Открыть папку",
        "Revoke legacy access" => "Отозвать прежний доступ",
        "Project directory (optional)" => "Папка проекта (необязательно)",
        "Host coding tools use their own authorized workspace. They do not need an Agent Chat folder." => "Инструменты среды работают в её разрешённых папках. Выбирать папку в Agent Chat для них не нужно.",
        "Absolute project directory" => "Абсолютный путь к папке проекта",
        "Absolute project directory…" => "Абсолютный путь к папке проекта…",
        "Browse…" => "Обзор…",
        "A project sets the task scope and starting directory. Local execution works without a project. Changing this binding clears execution trust." => {
            "Проект определяет область задачи и начальную папку. Локальные действия доступны и без проекта. Смена папки сбрасывает доверие к выполнению."
        }
        "Project working folder" => "Рабочая папка проекта",
        "Default working folder" => "Рабочая папка по умолчанию",
        "No authorized working folder. Agent Chat does not use its own working directory." => "Рабочая папка недоступна. Agent Chat не использует вместо неё папку приложения.",
        "A project is optional. File tools only see the working folder shown here." => "Проект необязателен. Файловые инструменты видят только эту рабочую папку.",
        "Local commands: enabled in this chat" => "Локальные команды: включены в этом чате",
        "Local commands: blocked by project policy" => "Локальные команды: запрещены настройкой проекта",
        "Local commands: review the changed scope" => "Локальные команды: область изменилась, проверьте допуск",
        "Local commands: working folder unavailable" => "Локальные команды: рабочая папка недоступна",
        "Local commands: off" => "Локальные команды: выключены",
        "Saved for this chat across tasks, Workers and restarts." => "Профиль чата сохраняется между задачами, при смене агента и после перезапуска.",
        "Commands run as your Windows user without an Agent Chat sandbox. The folder is only their starting directory." => "Команды выполняются от вашего пользователя Windows без песочницы Agent Chat. Папка задаёт только начальный каталог.",
        "Commands still need a current signed instruction and any required platform approval." => "Командам всё равно нужна актуальная подписанная инструкция и предусмотренные платформой подтверждения.",
        "Parallel local commands" => "Параллельные локальные команды",
        "Wait for active local commands before changing parallel scheduling" => "Дождись завершения активных локальных команд, прежде чем менять режим параллельности.",
        "Turn on only for independent commands. Agent Chat cannot detect all shared files or other effects." => "Включай только для независимых команд. Agent Chat не может обнаружить все общие файлы и другие пересечения.",
        "Shell disabled: use scoped file tools to read." => "Оболочка выключена. Чтение через файловые инструменты по-прежнему доступно.",
        "Approved working folder" => "Разрешённая рабочая папка",
        "Approve working folder…" => "Разрешить рабочую папку…",
        "Set shared working folder" => "Указать общую рабочую папку",
        "Revoke shared working folder" => "Отозвать общую рабочую папку",
        "A shared folder is available to authorized Workers in every chat unless that chat selects another folder. Scoped file tools only." => "Общая папка доступна авторизованным рабочим во всех чатах без отдельной папки. Только файловые инструменты.",
        "Revoke working folder" => "Отозвать доступ к папке",
        "Approved folder uses scoped file tools only. Local commands are off." => "Доступны только файловые инструменты внутри этой папки. Локальные команды выключены.",
        "Enable local commands" => "Разрешить локальные команды",
        "Turn off local commands" => "Выключить локальные команды",
        "Revocation blocks new commands; stop an already running process from its tool card." => "Отзыв блокирует новые команды. Уже запущенный процесс можно остановить в его карточке.",
        "Local commands are only available for a managed Worker chat" => "Локальные команды доступны только в чатах рабочих агентов.",
        "Working folder changed; reopen Access" => "Рабочая папка изменилась. Откройте «Доступ» заново.",
        "Chat profile changed; reopen Access" => "Профиль чата изменился. Откройте «Доступ» заново.",
        "Project writes are forbidden by the owner" => "Владелец запретил запись в проект.",
        "A project is optional. Its folder scopes typed file tools and starts commands. Changing the folder turns off this chat’s local commands profile." => "Проект необязателен. Его папка ограничивает файловые инструменты и задаёт старт команд. Смена папки выключает локальные команды в этом чате.",
        "Managed access" => "Управляемый доступ",
        "Local execution" => "Локальное выполнение",
        "Manage" => "Управлять",
        "Assign a connected agent to authorize access." => {
            "Чтобы разрешить доступ, назначьте подключённого агента."
        }
        "No active assignment." => "Нет активного назначения.",
        "Managed project access" => "Доступ агента к проекту",
        "This bridge can read bounded UTF-8 files from the selected project. It cannot run commands, write files, or intercept other tools. Each read is attributed in the transcript." => {
            "Приложение может читать ограниченные по размеру файлы UTF‑8 из выбранного проекта. Выполнять команды, записывать файлы или перехватывать другие инструменты нельзя. Каждое чтение отмечается в чате."
        }
        "No project selected. Use the Project tab." => {
            "Проект не выбран. Откройте вкладку «Проект»."
        }
        "Set up Windows Hello" => "Настроить Windows Hello",
        "Windows Hello in app settings" => "Windows Hello в настройках приложения",
        "One authorization signs your managed messages for up to 24 hours in this process. Project and platform permissions are separate." => {
            "Одно подтверждение подписывает ваши сообщения агентам до 24 часов в этом процессе. Доступ к проекту и разрешения платформы действуют отдельно."
        }
        "Signing active. Time remaining:" => "Подпись активна. Осталось:",
        "Owner messages are signed in the active device session." => "Сообщения владельца подписываются в авторизованной сессии устройства.",
        "Owner messages are unsigned without device authorization." => "Без авторизации устройства сообщения владельца не подписываются.",
        "Isolated fixture identity; Windows Hello was not used." => {
            "Изолированная тестовая учётная запись. Windows Hello не использовался."
        }
        "Authorized until" => "Авторизовано до",
        "Device not authorized" => "Устройство не авторизовано",
        "Windows Hello credential paired" => "Учётные данные Windows Hello привязаны",
        "Authorize device" => "Авторизовать устройство",
        "Reauthorize device" => "Авторизовать повторно",
        "Public owner fingerprint" => "Публичный отпечаток владельца",
        "Copy public fingerprint" => "Скопировать публичный отпечаток",
        "Patch diff" => "Изменения патча",
        "Forbid project writes" => "Запретить запись в проект",
        "Scoped reads are available to the active worker." => "Подключённый рабочий может читать файлы в рамках проекта.",
        "Connect a worker to read this project." => "Подключите рабочего, чтобы он мог читать этот проект.",
        "Writes are blocked for this project; reads are unaffected." => "Запись в этот проект заблокирована. Чтение по-прежнему доступно.",
        "Writes require an active device authorization and a current signed task." => "Для записи нужны авторизованное устройство и актуальное подписанное задание.",
        "Agent requests Windows Hello" => "Агент запрашивает Windows Hello",
        "Authorize with Windows Hello" => "Подтвердить через Windows Hello",
        "Return to chat" => "Вернуться к чату",
        "New messages are signed automatically. Previous messages do not change." => "Новые сообщения подписываются автоматически. Предыдущие сообщения не меняются.",
        "Verify your identity to sign new messages automatically. This does not approve any task." => "Подтвердите личность, чтобы новые сообщения подписывались автоматически. Это не одобряет никаких заданий.",
        "Remove Windows Hello binding" => "Удалить привязку Windows Hello",
        "Confirm this credential for the local broker." => {
            "Подтвердите привязку к этому приложению."
        }
        "Confirm Windows Hello pairing" => "Подтвердить привязку Windows Hello",
        "The Leader conversation does not grant project access." => {
            "Чат руководителя не даёт доступ к проекту."
        }
        "Scope is this assignment and project only. Reads are bounded; each patch needs its own review. No shell or interception." => {
            "Доступ только для этого назначения и проекта. Чтение ограничено, каждый патч требует отдельного подтверждения. Без командной оболочки и перехвата."
        }
        "Authorize this device in app settings before granting project reads." => {
            "Перед доступом к проекту авторизуйте устройство в настройках приложения."
        }
        "Chat identity and signing" => "Проверка личности и подпись чата",

        "Verify device for up to 24 h" => "Подтвердить устройство на срок до 24 ч",
        "Verification alone does not grant file access. Enable it separately for this assignment." => {
            "Подтверждение устройства само по себе не даёт доступ к файлам. Разрешите его отдельно для этого назначения."
        }
        "Reads enabled for this assignment" => "Чтение разрешено для этого назначения",
        "No access granted" => "Доступ не выдан",
        "Revoke" => "Отозвать",
        "Allow reads" => "Разрешить чтение",
        "Revoke device authorization" => "Отозвать разрешение устройства",
        "Project selection is optional. Enable authorizes the native shell unless the launcher overrides or disables it." => {
            "Выбор проекта необязателен. Включение разрешает штатную оболочку, если её не запретил или не заменил лаунчер."
        }
        "Parallel shell" => "Параллельное выполнение команд",
        "Concurrent shell commands can have conflicting effects." => {
            "Одновременные команды могут конфликтовать друг с другом."
        }
        "Approved sensitive actions" => "Одобренные чувствительные действия",
        "None" => "Нет",
        "Managed activity" => "Активность агента",
        "Only managed MCP and proxy activity is observed. Host inference and other tools are not visible." => {
            "Видна только активность MCP и встроенного посредника. Работа модели на хосте и чужие инструменты не видны."
        }
        "Steering" => "Управление агентом",
        "Delivery" => "Доставка",
        "Controls future writes only; does not terminate running processes" => {
            "Применяется к будущей записи. Уже запущенные процессы не останавливаются."
        }
        "Observed activity" => "Наблюдаемая активность",
        "Cloud inference state is unknown." => "Состояние облачной модели неизвестно.",
        "Notification sound" => "Звук уведомлений",
        "Attach image snapshot" => "Прикрепить изображение",
        "Find messages, commands or output…" => "Найти сообщение, команду или результат…",
        "Runtime notice" => "Служебное уведомление",
        "Approve" => "Разрешить",
        "Confirms this action only; does not grant OS or platform permissions" => {
            "Подтверждает только это действие. Не выдаёт разрешения ОС или платформы."
        }
        "Remove attachment" => "Убрать вложение",
        "Your own answer…" => "Свой ответ…",
        "Preview attached image" => "Просмотреть вложенное изображение",
        "Remove image attachment" => "Убрать изображение",
        "Assignment" => "Назначение",
        "Slot" => "Слот",
        "Destination" => "Назначение",
        "Status" => "Статус",
        "App settings" => "Настройки приложения",
        "Local Codex integration, off until you connect it." => "Локальное подключение Codex. Не включается само.",
        "Back to app settings" => "К настройкам",
        "Not checked" => "Не проверено",
        "Not connected" => "Не подключено",
        "Configured in Codex" => "Подключено в Codex",
        "Conflicting Codex entry" => "Конфликт настройки Codex",
        "Supported Codex CLI unavailable" => "Поддерживаемый Codex CLI недоступен",
        "Could not check Codex settings" => "Не удалось проверить настройки Codex",
        "Unavailable in demo mode" => "Недоступно в деморежиме",
        "Checking Codex…" => "Проверяем Codex…",
        "Agent Chat tools on local loopback:" => "Локальные инструменты Agent Chat:",
        "Restore and Reset need the exact private code from the owner." => "Для восстановления и сброса нужен точный приватный код владельца.",
        "Configure saves no credentials and starts no model." => "Настройка не сохраняет ключи и не запускает модель.",
        "Saved. Restart MCP in Codex to apply it to an open client." => "Сохранено. Чтобы применить настройку в открытом Codex, перезапустите MCP в его настройках.",
        "Removed from Codex settings. Restart MCP in Codex to unload it from an open client." => "Отключено в настройках. Чтобы убрать инструменты из открытого Codex, перезапустите MCP в его настройках.",
        "Agent Chat tools confirmed by Codex:" => "Инструменты Agent Chat подтверждены в Codex:",
        "No model was started." => "Модель не запускалась.",
        "The entry is saved, but Codex did not verify the current Agent Chat tool list and schemas. Start the updated Agent Chat on port 8765 and reload MCP in Codex." => "Запись сохранена, но Codex не подтвердил актуальный список и схемы инструментов Agent Chat. Запустите обновлённый Agent Chat на порту 8765 и перезагрузите MCP в Codex.",
        "This Agent Chat instance does not use port 8765." => "Agent Chat запущен не на порту 8765.",
        "Codex did not confirm the change. Check again before retrying; another configuration edit may have intervened." => "Codex не подтвердил изменение. Проверьте ещё раз перед повтором: возможно, настройки изменились.",
        "Another agent_chat entry already exists. Agent Chat will not replace or remove it." => "Уже есть другая настройка с именем agent_chat. Agent Chat не заменит и не удалит её.",
        "For manual setup, first check Codex’s MCP settings; only add agent_chat if that name is free." => "Для ручной настройки проверьте список MCP в Codex. Добавляйте agent_chat, только если имя свободно.",
        "Configure" => "Настроить",
        "Disconnect" => "Отключить",
        "Verify" => "Проверить",
        "Codex setup guide" => "Справка Codex",
        "Copy TOML" => "Скопировать TOML",
        "Preferences apply to this desktop app only." => {
            "Настройки действуют только в этом приложении."
        }
        "Messages, model names and MCP data are not translated." => {
            "Сообщения, названия моделей и данные MCP не переводятся."
        }
        "Done" => "Готово",
        "Enable orchestrator" => "Включить оркестратора",
        "Leader disconnected" => "Руководитель не подключён",
        "Leader chat is pinned." => "Чат руководителя закреплён.",
        "Save Markdown" => "Сохранить Markdown",
        "Attachments" => "Вложения",
        "Attach files or paste a clipboard image" => "Прикрепить файлы или вставить изображение",
        "Paste clipboard image" => "Вставить изображение из буфера",
        "Reads only the current clipboard item after you choose this action." => {
            "Читает только текущий элемент буфера по вашему нажатию."
        }
        "No image in the current clipboard selection." => {
            "В выбранном элементе буфера нет изображения."
        }

        "Review this exact change. Approval applies to this patch only." => {
            "Проверьте точную правку. Разрешение действует только на этот патч."
        }
        "Decline patch" => "Отклонить патч",
        "Approve this patch" => "Одобрить этот патч",
        "Awaiting review" => "Ждёт подтверждения",
        "Patch preview" => "Предпросмотр патча",

        "Could not save Markdown to a new file" => "Не удалось сохранить Markdown в новый файл",
        "bytes" => "байт",
        crate::pool::ORCHESTRATOR_NEEDS_OPEN_SLOT => {
            "Освободите один рабочий слот, чтобы включить оркестратора."
        }
        crate::pool::ORCHESTRATOR_LEADER_OCCUPIED => {
            "Отмените запрос или завершите сессию руководителя, чтобы выключить оркестратора."
        }
        "Open launch request" => "Открыть запрос запуска",
        "Launch request" => "Запрос запуска",
        "Copying private request…" => "Копируется приватный запрос…",
        "Request copied. Not sent." => "Запрос скопирован. Не отправлен.",
        "Could not copy the request." => "Не удалось скопировать запрос.",
        "New chat in project" => "Новый чат в проекте",
        "Expand project" => "Развернуть проект",
        "Collapse project" => "Свернуть проект",
        "This project directory is unavailable." => "Папка проекта недоступна.",
        "This project is no longer in the chat list." => "Этого проекта больше нет в списке чатов.",
        "Workers" => "Рабочие",
        "Add worker" => "Добавить рабочего",
        "Not assigned" => "Не назначен",
        "Disabled" => "Выключен",
        "Connected" => "Подключён",
        "No free worker slot" => "Нет свободного слота рабочего",
        "The owner disabled new orchestration requests" => {
            "Новые запросы оркестратора отключены владельцем"
        }
        "Request launch" => "Запросить запуск",
        "Copy request" => "Скопировать запрос",
        "Request copied" => "Запрос скопирован",
        "Copy a private request to your Dot. Nothing is sent automatically." => {
            "Скопируйте приватный запрос для Dot. Ничего не отправляется автоматически."
        }
        "Dot chooses and launches the optional Leader only with your authorization." => {
            "Dot выбирает и запускает Руководителя только с вашего разрешения."
        }
        "Existing session stays open." => "Текущая сессия не остановлена.",
        "A pre-existing connection occupies this slot." => "Слот занят прежним подключением.",
        "Stop session" => "Остановить сессию",
        "Cancel request" => "Отменить запрос",
        "The queued request is cancelled; no host is stopped." => {
            "Запрос из очереди отменится. Хост не будет остановлен."
        }
        "History stays. Dot checks the old host first." => {
            "История сохранится. Состояние прежнего хоста проверит Dot."
        }
        "Dot decides. The slot stays occupied until confirmed." => {
            "Решает Dot. Слот занят до подтверждения."
        }
        "Only local access is revoked; no host is stopped." => {
            "Отзывается только локальный доступ. Хост не остановится."
        }
        "Restore is for inactive sessions; choose Reset to request a fresh running session" => {
            "Восстановление доступно только для неактивных сессий. Для работающей сессии выберите «Сбросить»."
        }
        "Reset queued. The old session has not been stopped." => {
            "Запрос на сброс в очереди. Прежняя сессия ещё не остановлена."
        }
        "Restore queued. The old session has not been stopped." => {
            "Запрос на восстановление в очереди. Прежняя сессия ещё не остановлена."
        }
        "Slot is no longer available" => "Этот слот больше не свободен",
        "No free agent slot" => "Нет свободного слота агента",
        "Setup invitation expired, replaced, or consumed" => {
            "Приглашение истекло, заменено или уже использовано"
        }
        "Run does not have a pending stop request" => {
            "Для сессии нет ожидающего запроса на остановку"
        }
        "Only pending launches can be copied" => {
            "Скопировать можно только ожидающий запрос на запуск"
        }
        "Controller is not paired or its credential expired" => {
            "Контроллер не подключён или срок разрешения истёк"
        }
        _ => text,
    }
}
