//! Desktop UI only. Never feed message text, paths or MCP payloads to this catalog.
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum UiLanguage {
    English,
    Russian,
}
impl UiLanguage {
    pub(super) fn from_saved(value: Option<&str>) -> Self {
        if value == Some("ru") {
            Self::Russian
        } else {
            Self::English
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
        "Close details" => "Закрыть сведения",
        "Recent activity" => "Недавняя активность",
        "Go to chat" => "Перейти в чат",
        "Release from chat" => "Освободить агента",
        "Keep chat history; make this Worker available" => "Сохранить историю и освободить агента",
        "Release local slot" => "Освободить локальный слот",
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
        "Controller setup" => "Настройка контроллера",
        "Dot controller setup" => "Настройка контроллера Dot",
        "Setup" => "Настройка",
        "Pair Dot and optionally configure a Leader" => {
            "Подключить Dot и при желании назначить Руководителя"
        }
        "A Leader is optional. Only your paired Dot chooses one during onboarding." => {
            "Руководитель не обязателен. Его выбирает подключённый Dot при настройке."
        }
        "Copy the private setup into your Dot conversation. Dot asks whether you want GPT-6.3 Astra, GPT-6.2 Sol, or no Leader." => {
            "Вставьте приватные данные настройки в чат Dot. Dot спросит, кого назначить Руководителем: GPT-6.3 Astra, GPT-6.2 Sol или никого."
        }
        "A Leader listens only for structured requests, not ordinary conversation text. Launch, reset, restore and stop wait for Dot outcomes." => {
            "Руководитель слушает только структурированные запросы, а не обычные сообщения. Запуск, сброс, восстановление и остановка ждут решения Dot."
        }
        "Copy setup for Dot" => "Скопировать настройки для Dot",
        "Controller paired" => "Контроллер подключён",
        "No paired controller" => "Контроллер не подключён",
        "Revoke controller pairing" => "Отозвать подключение контроллера",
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
        "Listening" => "Слушает",
        "Listening · legacy" => "Слушает · старый MCP",
        "Legacy connection" => "Старое подключение",
        "No recent signal · legacy" => "Нет свежего сигнала · старый MCP",
        "Controller channel ready" => "Канал контроллера готов",
        "No recent signal" => "Нет свежего сигнала",
        "Awaiting Dot" => "Ожидает Dot",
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
        "Messages are unsigned. Open trusted device settings." => {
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
        "Delivered" => "Доставлено",
        "Read" => "Прочитано",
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
        "Project directory (optional)" => "Папка проекта (необязательно)",
        "Absolute project directory" => "Абсолютный путь к папке проекта",
        "Absolute project directory…" => "Абсолютный путь к папке проекта…",
        "Browse…" => "Обзор…",
        "A project sets the task scope and starting directory. Local execution works without a project. Changing this binding clears execution trust." => {
            "Проект определяет область задачи и начальную папку. Локальные действия доступны и без проекта. Смена папки сбрасывает доверие к выполнению."
        }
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
        "Preferences apply to this desktop app only." => {
            "Настройки действуют только в этом приложении."
        }
        "Messages, model names and MCP data are not translated." => {
            "Сообщения, названия моделей и данные MCP не переводятся."
        }
        "Done" => "Готово",
        "Enable orchestrator" => "Включить оркестратора",
        crate::pool::ORCHESTRATOR_NEEDS_OPEN_SLOT => {
            "Освободите один рабочий слот, чтобы включить оркестратора."
        }
        crate::pool::ORCHESTRATOR_LEADER_OCCUPIED => {
            "Отмените запрос или завершите сессию руководителя, чтобы выключить оркестратора."
        }
        "Open launch request" => "Открыть запрос запуска",
        "Launch request" => "Запрос запуска",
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
