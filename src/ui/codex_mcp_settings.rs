//! Explicitly navigated global app settings page for the local Codex adapter.
use super::{El, INK, MUTED, BG, PANEL, State, Icon, UiLanguage, c, canvas, col, i18n::tr, l, row};
use super::action_style::text_button as btn;
use crate::codex_mcp::{self, Action, ConfiguredTools, Detail, Inspection, Report, Status};
use std::{sync::mpsc::{self, Receiver, TryRecvError},time::{Duration,Instant}};

pub(super) struct Pane {
    pub enabled: bool,
    pub report: Report,
    configured_tools:Option<ConfiguredTools>,
    open_tool:Option<(usize,String)>,
    usage:Option<std::collections::BTreeMap<String,crate::store::McpToolUsage>>,
    job: Option<Receiver<(Inspection,Option<std::collections::BTreeMap<String,crate::store::McpToolUsage>>)>>,
    job_action:Option<Action>,
    retry_sync:Option<(Instant,u8)>,
    #[cfg(test)]
    pub fixture: Option<fn(Action, bool) -> Report>,
}
impl Default for Pane {
    fn default() -> Self {
        Self {
            enabled: false,
            report: Report::new(Status::Unknown,Detail::None),
            configured_tools:None,open_tool:None,usage:None,job: None,job_action:None,retry_sync:None,
            #[cfg(test)]
            fixture: None,
        }
    }
}
impl Pane {
    fn start(&mut self, action: Action, current_endpoint: bool,store:crate::store::Store) {
        if !self.enabled || self.job.is_some() {return;}
        let (send,recv)=mpsc::sync_channel(1);
        #[cfg(test)]
        let Some(job) = self.fixture else { return; }; // Unit tests never access a real Codex home.
        #[cfg(not(test))]
        let job = codex_mcp::run;
        match std::thread::Builder::new().name("codex-mcp-settings".into()).spawn(move || {
            let result=job(action,current_endpoint);
            let _=send.send((Inspection::from(result),store.local_mcp_tool_usage().ok()));
        }) {
            Ok(_)=>{self.job=Some(recv);self.job_action=Some(action);},
            Err(_)=>{self.report=Report::new(Status::CheckFailed,Detail::None);self.configured_tools=None;self.open_tool=None;self.usage=None;},
        }
    }
    pub(super) fn poll(&mut self) -> bool {
        let Some(job)=self.job.as_ref() else {return false;};
        let (result,usage)=match job.try_recv() {
            Ok(result)=>result,
            Err(TryRecvError::Empty)=>return false,
            Err(TryRecvError::Disconnected)=>(Report::new(Status::CheckFailed,Detail::None).into(),None),
        };
        self.report=result.report;
        self.configured_tools=result.tools;
        self.usage=usage;
        if self.open_tool.as_ref().is_some_and(|(i,name)|self.configured_tools.as_ref().and_then(|list|list.names.get(*i))!=Some(name)){self.open_tool=None;}
        self.job=None;
        true
    }
}
impl State {
    pub(super) fn run_codex_mcp(&mut self, action: Action) {
        self.codex_mcp.start(action,self.endpoint==codex_mcp::ENDPOINT,self.store.clone());
    }

    fn configure_codex_mcp(&mut self) {
        if self.endpoint!=codex_mcp::ENDPOINT||!self.codex_mcp.enabled{return;}
        self.codex_mcp.retry_sync=Some((Instant::now(),3));
        self.advance_codex_sync();
    }

    fn advance_codex_sync(&mut self)->bool{
        if self.codex_mcp.job.is_some(){return false;}
        let Some((at,left))=self.codex_mcp.retry_sync else{return false;};
        if Instant::now()<at{return false;}
        self.codex_mcp.retry_sync=(left>1).then(||(Instant::now()+Duration::from_secs(2),left-1));
        self.run_codex_mcp(Action::Connect);
        true
    }

    pub(super) fn poll_codex_mcp(&mut self)->bool {
        if !self.codex_mcp.poll(){return self.advance_codex_sync();}
        let action=self.codex_mcp.job_action.take();
        if matches!(self.codex_mcp.report.detail,Detail::Connected|Detail::Disconnected){
            self.store.clear_codex_mcp_observation();
        }
        if self.codex_mcp.report.detail==Detail::Disconnected {
            self.codex_mcp.retry_sync=None;
        }
        if action==Some(Action::Connect)&&self.codex_mcp.report!=Report::new(Status::CheckFailed,Detail::ReadUnconfirmed) {
            // An uncertain write/explicit conflict always stops automatic writes.
            self.codex_mcp.retry_sync=None;
        }
        self.advance_codex_sync();
        true
    }

}
fn note(source: &str) -> El { l(tr(source),11.5,450.,MUTED).wrap().min_w(0.) }

/// These controls rest on an already-raised settings card, unlike ordinary
/// text actions elsewhere. Use a visibly distinct tile at rest and on hover.
fn settings_action(label:&str,primary:bool)->El{
    btn(label,primary).fill(c(super::action_style::ACTION_TILE)).hover(c("#414141")).press(c("#292929")).press_on_return()
}

fn status_text(status: Status) -> (&'static str,&'static str) {
    match status {
        Status::Unknown => ("Codex settings not checked", MUTED),
        Status::NotConnected => ("Agent Chat is not configured in Codex", MUTED),
        Status::UpgradeAvailable => ("Agent Chat Codex configuration differs", "#edb876"),
        Status::Configured => ("Agent Chat entry saved in Codex config", "#b6d480"),
        Status::Conflict => ("Conflicting Codex entry", "#edb876"),
        Status::CheckFailed => ("Could not check Codex settings", "#edb876"),
    }
}
fn detail_text(detail: Detail) -> Option<&'static str> {
    match detail {
        Detail::None => None,
        Detail::Connected => Some("Reload MCP in an already open Codex session to apply the updated settings."),
        Detail::Disconnected => Some("Removed from Codex settings. Restart MCP in Codex to unload it from an open client."),
        Detail::ToolsUnverified => None,
        Detail::WrongEndpoint => Some("This Agent Chat instance does not use port 8765."),
        Detail::ReadUnconfirmed => Some("Could not read the Codex config file. Check CODEX_HOME and file permissions. Nothing was written."),
        Detail::WriteRejected => Some("Could not safely update the Codex config file. Check file permissions or concurrent edits, then Verify."),
    }
}

fn tool_count(tools:Option<&ConfiguredTools>)->El{
    let endpoint="127.0.0.1:8765";
    let text=tools.map_or_else(||endpoint.to_owned(),|list|format!("{endpoint} · {} {}",list.names.len(),tr("MCP tools")));
    l(text,11.5,450.,MUTED).wrap().min_w(0.).key("codex-mcp-tool-count")
}
// Concise presentation copy is separate from the authoritative catalog.
// The full instruction below is retrieved verbatim from the actual MCP tool.
fn short_tool(name:&str)->(Icon,&'static str,&'static str){
    match name{
        "read_chat_skill"=>(Icon::FileText,"Read the agent workflow guide","Прочитать инструкцию по работе"),
        "managed_connect"=>(Icon::Plug,"Connect an agent and receive its inbox","Подключить агента и получить входящие"),
        "managed_status"=>(Icon::Info,"Inspect the connected agent and assignment","Проверить состояние агента и назначение"),
        "managed_read_inbox"=>(Icon::Down,"Read addressed messages and attachments","Получить адресованные сообщения и вложения"),
        "managed_report_signature_check"=>(Icon::ShieldVerified,"Request proof and report signature verdict","Получить доказательство и сообщить результат проверки подписи"),
        "managed_read_history"=>(Icon::Chat,"Read permitted conversation history","Прочитать доступную историю чата"),
        "managed_get_project_context"=>(Icon::Folder,"Inspect workspace and execution profile","Узнать рабочую папку и режим выполнения"),
        "managed_report_activity"=>(Icon::Bot,"Report public activity","Сообщить о текущей работе"),
        "managed_set_chat_title"=>(Icon::Edit,"Rename the current chat","Назвать текущий чат"),
        "managed_send_message"=>(Icon::Send,"Send progress, a reply or final result","Отправить промежуточный или итоговый ответ"),
        "managed_disconnect"=>(Icon::Release,"Disconnect the idle local agent","Отключить свободного локального агента"),
        "managed_request_owner_authorization"=>(Icon::Shield,"Ask for authorization to sign new messages","Запросить авторизацию для подписи новых сообщений"),
        "managed_list_operations"=>(Icon::Info,"List own operation metadata and totals","Журнал своих операций и итоги"),
        "managed_get_operation"=>(Icon::Info,"Inspect existing operation and output","Получить состояние и вывод существующей операции"),
        "managed_list_artifacts"=>(Icon::ArtifactLibrary,"List accessible chat artifacts","Получить список доступных артефактов"),
        "managed_read_artifact"=>(Icon::File,"Read an artifact preview or original bytes","Прочитать предпросмотр или оригинал артефакта"),
        "managed_publish_artifact"=>(Icon::ArtifactLibrary,"Reference a local file or publish supplied bytes","Добавить ссылку на файл или переданные байты"),
        "managed_exec_command"=>(Icon::Go,"Run an authorized local command","Выполнить разрешённую локальную команду"),
        "managed_write_stdin"=>(Icon::Send,"Send input to a running process","Передать ввод запущенному процессу"),
        "managed_apply_patch"=>(Icon::Edit,"Apply a checked file patch","Применить проверенный патч к файлам"),
        "managed_read_file"=>(Icon::FileText,"Read files or selected line ranges","Прочитать файлы или диапазоны строк"),
        "managed_list_dir"=>(Icon::FolderOpen,"List permitted directory entries","Показать содержимое доступной папки"),
        "managed_view_image"=>(Icon::FileImage,"View an image in the current scope","Посмотреть изображение в доступной области"),
        "managed_list_mcp_servers"=>(Icon::Plug,"Discover configured external MCP servers","Найти настроенные внешние MCP-серверы"),
        "managed_list_mcp_tools"=>(Icon::Plug,"List external tool names and schemas","Получить список и схемы внешних инструментов"),
        "managed_list_mcp_resources"=>(Icon::File,"List external MCP resources","Получить список внешних MCP-ресурсов"),
        "managed_list_mcp_resource_templates"=>(Icon::FileText,"List external MCP resource templates","Получить шаблоны внешних MCP-ресурсов"),
        "managed_read_mcp_resource"=>(Icon::FileText,"Read a selected external MCP resource","Прочитать выбранный внешний MCP-ресурс"),
        "managed_call_mcp_tool"=>(Icon::Plug,"Invoke an authorized external tool","Вызвать разрешённый внешний инструмент"),
        "managed_tool_search"=>(Icon::Search,"Find external tools and schemas","Найти внешние инструменты и их схемы"),
        "managed_exec"=>(Icon::Go,"Run a JavaScript Code Mode cell","Выполнить JavaScript-сценарий Code Mode"),
        "managed_wait"=>(Icon::Info,"Observe or stop a Code Mode script","Наблюдать или остановить сценарий Code Mode"),
        "managed_cancel_operation"=>(Icon::Stop,"Request stop of one operation","Запросить остановку конкретной операции"),
        "managed_resize_terminal"=>(Icon::Panel,"Resize a running ConPTY terminal","Изменить размер работающего ConPTY-терминала"),
        "managed_start_work"=>(Icon::Play,"Start or resume own work turn","Начать или возобновить свой рабочий ход"),
        "managed_goal_create"=>(Icon::Plan,"Create goal metadata","Создать цель"),
        "managed_goal_edit"=>(Icon::Edit,"Edit goal task structure","Изменить структуру задачи"),
        "managed_goal_status"=>(Icon::Info,"Inspect or wait for goal status","Проверить или ожидать статус цели"),
        "managed_goal_current_task"=>(Icon::Plan,"Read current goal task","Прочитать текущую задачу цели"),
        "managed_goal_control"=>(Icon::Stop,"Control goal lifecycle and receipts","Управлять состоянием цели и результатами"),
        "managed_get_plan"=>(Icon::Plan,"Read the chat's current plan","Прочитать текущий план чата"),
        "managed_update_plan"=>(Icon::Plan,"Update the task checklist","Обновить чеклист выполнения задачи"),
        "managed_session_change_status"=>(Icon::Info,"Inspect an exact session-change request","Проверить конкретный запрос смены сессии"),
        "managed_session_change_feedback"=>(Icon::Chat,"Report a decision on a session change","Сообщить решение по смене сессии"),
        "managed_complete_session_change"=>(Icon::Restore,"Complete the validated session change","Завершить проверенную смену сессии"),
        "managed_host_launch_handoff"=>(Icon::Go,"Coordinate an exported host launch request","Согласовать переданный запрос запуска хоста"),
        "managed_host_read"=>(Icon::FileText,"Read a scoped snapshot or history","Прочитать ограниченный снимок или историю"),
        "managed_admin_action"=>(Icon::Gear,"Manage local app state, chats and slots","Управлять состоянием приложения, чатами и слотами"),
        "managed_find_repository"=>(Icon::Search,"Find a repository in the authorized workspace","Найти репозиторий в доступной рабочей области"),
        "managed_preview_ui"=>(Icon::FileImage,"Render a JSX preview without sending it","Отобразить предпросмотр JSX без отправки"),
        "managed_search_files"=>(Icon::Search,"Search paths or text without a shell","Искать текст или пути без оболочки"),
        "managed_dap"=>(Icon::Search,"Debug an owned diagnostic process","Диагностика тестового процесса"),
        "managed_lsp"=>(Icon::Search,"Navigate source through a language server","Навигация по коду через языковой сервер"),
        "managed_control_events"=>(Icon::Info,"Read structured Leader control events","Прочитать структурированные события управления"),
        "managed_control_feedback"=>(Icon::Chat,"Report the exact control request outcome","Сообщить результат конкретного запроса управления"),
        "managed_control_handoff"=>(Icon::Link,"Export authorization for an exact stop request","Передать разрешение конкретного запроса остановки"),
        "managed_decline_launch"=>(Icon::Close,"Decline a pending launch","Отклонить ожидающий запрос запуска"),
        "managed_update_stop"=>(Icon::Stop,"Report the stop request disposition","Сообщить состояние запроса остановки"),
        "managed_wait_leader"=>(Icon::Leader,"Wait for Leader inbox or control events","Ожидать входящие и события управления Leader"),
        "managed_propose_allocation"=>(Icon::Plan,"Propose a task allocation","Предложить распределение задач"),
        "managed_read_leader_advice"=>(Icon::Leader,"Read Leader advice","Прочитать рекомендацию Leader"),
        _=>(Icon::Plug,"Published MCP tool","Опубликованный MCP-инструмент"),
    }
}
fn local(s:&State,en:&'static str,ru:&'static str)->&'static str{
    if s.language==UiLanguage::Russian{ru}else{en}
}
fn usage_icon(tint:&str)->El{
    let color=c(tint);
    let shape=rune::Shape::new().stroke(vec![[5.,19.],[5.,13.]],2.,color)
        .stroke(vec![[12.,19.],[12.,8.]],2.,color)
        .stroke(vec![[19.,19.],[19.,4.]],2.,color).view_box(24.,24.);
    canvas(shape).size(16.,16.).shrink()
}
fn tool_line(s:&State,index:usize,name:&str,description:Option<&str>)->El{
    let Some(full)=description else{
        return col().key(format!("codex-config-tool-{index}")).w_full().min_w(0.).gap(3.).py(5.)
            .child(l(name,12.5,650.,INK).wrap().min_w(0.))
            .child(l(tr("This tool is not recognized"),11.5,450.,MUTED).wrap().min_w(0.));
    };
    let (icon,en,ru)=short_tool(name);
    let expanded=s.codex_mcp.open_tool.as_ref().is_some_and(|(i,n)|*i==index&&n==name);
    let name_owned=name.to_owned();
    let label=if expanded{local(s,"Hide full instruction","Скрыть полную инструкцию")}else{local(s,"View full instruction","Полная инструкция")};
    let label= format!("{label} · {name}");
    let stats=s.codex_mcp.usage.as_ref();
    let usage=stats.and_then(|m|m.get(name));
    let usage_text=if stats.is_none(){local(s,"Usage unavailable","Статистика недоступна").to_owned()}
        else if let Some(usage)=usage{format!("{} {}",local(s,"Recorded calls:","Записано вызовов:"),usage.calls)}
        else{local(s,"No recorded calls","Нет записанных вызовов").to_owned()};
    let count=if stats.is_none(){"—".to_owned()}else{usage.map_or(0,|u|u.calls).to_string()};
    let content=col().grow(1.).min_w(0.).gap(3.)
        .child(l(name,12.5,650.,INK).truncate().min_w(0.).help(name).key(format!("codex-tool-name-{index}")))
        .child(l(local(s,en,ru),11.5,450.,MUTED).truncate().min_w(0.).help(local(s,en,ru)).key(format!("codex-tool-brief-{index}")));
    let mut card=col().key(format!("codex-config-tool-{index}")).w_full().min_w(0.).gap(8.).padding(9.).radius(9.).fill(c(BG))
        .child(row().w_full().min_w(0.).gap(9.).items_center()
            .child(col().size(34.,34.).shrink().radius(8.).fill(c(super::action_style::ACTION_TILE)).items_center().justify_center().child(icon.draw(18.,INK)))
            .child(content)
            .child(row().items_center().gap(4.).shrink().help(&usage_text)
                .child(usage_icon(MUTED)).child(l(count,11.5,550.,MUTED).shrink().key(format!("codex-tool-usage-{index}"))))
            .child(super::action_style::text_button(if expanded{local(s,"Hide","\u{0421}\u{043a}\u{0440}\u{044b}\u{0442}\u{044c}")}else{local(s,"Details","\u{041f}\u{043e}\u{0434}\u{0440}\u{043e}\u{0431}\u{043d}\u{0435}\u{0435}")},false)
                .shrink().label(label.clone()).help(&label).key(format!("codex-tool-detail-toggle-{index}")).press_on_return().expanded(expanded)
                .on_press(move|s:&mut State|{
                    let selected=(index,name_owned.clone());
                    s.codex_mcp.open_tool=if s.codex_mcp.open_tool.as_ref()==Some(&selected){None}else{Some(selected)};
                })));
    if expanded{
        let mut detail=col().w_full().min_w(0.).radius(7.).fill(c(PANEL)).padding(10.).gap(5.).key(format!("codex-tool-detail-{index}"))
            .child(l(local(s,"Original MCP instruction","Оригинальная инструкция MCP"),11.5,650.,INK).wrap().min_w(0.))
            .child(l(full,12.,450.,INK).wrap().min_w(0.).key(format!("codex-tool-full-text-{index}")));
        detail=detail.child(row().items_center().gap(5.).child(usage_icon(MUTED))
            .child(l(usage_text,11.,550.,MUTED).wrap().min_w(0.).key(format!("codex-tool-usage-detail-{index}"))));
        if let Some(record)=usage{
            let counts=format!("{} {} · {} {}",local(s,"Direct:","Прямые:"),record.calls.saturating_sub(record.nested_calls),
                local(s,"Nested:","Вложенные:"),record.nested_calls);
            let result=format!("{} {} · {} {}",local(s,"Non-error responses:","Ответы без ошибки:"),record.completed,
                local(s,"Error responses:","Ответы с ошибкой:"),record.errors);
            let age=crate::approval::now().saturating_sub(record.last_used_at.max(0) as u64);
            let (n,unit)=if age<60{(age,local(s,"s","с"))}else if age<3600{(age/60,local(s,"min","мин"))}else if age<86400{(age/3600,local(s,"h","ч"))}else{(age/86400,local(s,"d","дн"))};
            let last=if s.language==UiLanguage::Russian{format!("Последний вызов: {n} {unit} назад")}else{format!("Last call: {n} {unit} ago")};
            detail=detail.child(l(counts,11.,450.,MUTED).wrap().min_w(0.))
                .child(l(result,11.,450.,MUTED).wrap().min_w(0.))
                .child(l(last,11.,450.,MUTED).wrap().min_w(0.).key(format!("codex-tool-last-used-{index}")));
        }
        card=card.child(detail);

    }
    card
}
fn configured_tool_list(s:&State,list:&ConfiguredTools)->El{
    let mut known=Vec::new();let mut unknown=Vec::new();
    for (i,name) in list.names.iter().enumerate(){
        match codex_mcp::configured_tool_description(name){
            Some(description)=>known.push(tool_line(s,i,name,Some(description))),
            None=>unknown.push(tool_line(s,i,name,None)),
        }
    }
    let mut body=col().key("codex-configured-tools").w_full().min_w(0.).gap(7.);
    if !known.is_empty(){
        body=body.child(l(tr("Configured tools"),13.,650.,INK).key("codex-config-known-heading"))
            .child(l(local(s,"Recorded MCP and nested Code Mode calls since tracking began; responses are not operation success.","Записанные вызовы MCP и вложенные вызовы Code Mode с начала учёта; ответы не означают успех операции."),11.5,450.,MUTED).wrap().min_w(0.))
            .children(known);
    }
    if !unknown.is_empty(){
        body=body.child(l(tr("Undefined tools"),13.,650.,INK).key("codex-config-undefined-heading").pt(5.))
            .children(unknown);
    }
    if list.names.is_empty()&&list.invalid_or_omitted==0{
        body=body.child(note("No explicit tool list in the local config"));
    }
    if list.invalid_or_omitted>0{
        body=body.child(l(format!("{}: {}",tr("Invalid or omitted tool names"),list.invalid_or_omitted),11.5,450.,MUTED).wrap().min_w(0.));
    }
    body
}
pub(super) fn body(s: &State) -> El {
    let p=&s.codex_mcp;
    let (status,tint)=if !p.enabled {("Unavailable in demo mode",MUTED)}
        else if p.job.is_some() {("Checking Codex…",MUTED)} else {status_text(p.report.status)};
    let mut body=col().key("codex-mcp-settings-page").w_full().min_w(0.).gap(10.)
        .child(row().items_center().gap(7.).min_w(0.)
            .child(col().size(7.,7.).radius(3.5).fill(c(tint)))
            .child(l(tr(status),13.,650.,tint).key("codex-mcp-status").min_w(0.).wrap()))
        .child(tool_count(p.configured_tools.as_ref()));
    if p.report.status==Status::Configured {
        let line=if s.store.codex_mcp_initialized_this_instance(){
            "MCP handshake seen. Codex tool loading is unverified."
        }else{"No Codex MCP handshake observed."};
        body=body.child(note(line).key("codex-mcp-handshake"));
    }
    if !p.enabled {return body;}
    if p.job.is_none() {
        if let Some(detail)=detail_text(p.report.detail){body=body.child(note(detail).key("codex-mcp-result"));}
        match p.report.status {
            Status::Conflict=>body=body.child(note("The Codex config has a conflicting Agent Chat entry, unsupported TOML, or a redirected file. It was left unchanged.")),
            Status::CheckFailed if p.retry_sync.is_some()=>body=body.child(note("Retrying the Codex settings check without another approval.")),
            _=>{},
        }
        if s.endpoint!=codex_mcp::ENDPOINT && p.report.status==Status::NotConnected {
            body=body.child(note("This Agent Chat instance does not use port 8765."));
        }
    }
    let busy=p.job.is_some();
    let mut actions=row().gap(7.).min_w(0.);
    if s.endpoint==codex_mcp::ENDPOINT&&matches!(p.report.status,Status::NotConnected|Status::UpgradeAvailable|Status::CheckFailed) {
        actions=actions.child(settings_action("Configure",true).key("codex-mcp-connect")
            .disabled(busy).on_press(|s:&mut State|s.configure_codex_mcp()));
    }
    if p.report.status==Status::Configured {
        actions=actions.child(settings_action("Disconnect",false).key("codex-mcp-disconnect").disabled(busy)
            .on_press(|s:&mut State|{
                s.codex_mcp.retry_sync=None;
                s.run_codex_mcp(Action::Disconnect);
            }));
    }
    body=body.child(actions.child(settings_action("Verify",false).key("codex-mcp-verify").disabled(busy)
        .on_press(|s:&mut State|s.run_codex_mcp(Action::Verify))));
    let footer=row().gap(7.).min_w(0.)
        .child(settings_action("Codex setup guide",false).key("codex-mcp-docs")
            .on_press(|_:&mut State,tx:&mut rune::Tx|{let _=tx.open_url(codex_mcp::DOCS);}));
    body=body.child(footer);
    if let Some(list)=&p.configured_tools{body=body.child(configured_tool_list(s,list));}
    else if matches!(p.report.status,Status::Configured|Status::UpgradeAvailable){body=body.child(note("No explicit tool list in the local config"));}
    body
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_actions_are_visible_at_rest_on_settings_card(){
        let store=crate::store::Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let mut state=State::new(store,codex_mcp::ENDPOINT.into());
        state.language=UiLanguage::Russian;
        state.open_settings(super::super::settings_page::Section::CodexMcp);
        state.codex_mcp.enabled=true;
        state.codex_mcp.report=Report::new(Status::Configured,Detail::None);
        let mut rt=rune::Runtime::new(state,super::super::view,(900.,720.),rune::Env::new(true,1.));
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
        if let Some(dir)=std::env::var_os("AGENT_CHAT_SETTINGS_PNG_DIR"){
            painter.capture_subtree(&mut rt,"settings-shell").unwrap().with_rgba(|w,h,rgba|
                image::save_buffer(std::path::PathBuf::from(dir).join("settings-codex-configured.png"),rgba,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
        }
        for key in ["codex-mcp-disconnect","codex-mcp-verify","codex-mcp-docs"]{
            let pixel=painter.capture_subtree(&mut rt,key).unwrap().with_rgba(|w,h,bytes|{
                let i=((h as usize/2)*w as usize+4)*4;
                [bytes[i],bytes[i+1],bytes[i+2]]
            }).unwrap();
            assert!(pixel[0]>=45&&pixel[0]==pixel[1]&&pixel[1]==pixel[2],"{key} must have a distinct dark tile at rest: {pixel:?}");
        }
    }

    #[test]
    fn configure_starts_unsigned_codex_sync_and_stops_on_conflict() {
        use std::sync::atomic::{AtomicU8,Ordering};
        static ATTEMPTS:AtomicU8=AtomicU8::new(0);
        let store=crate::store::Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let mut state=State::new(store,codex_mcp::ENDPOINT.into());
        state.open_settings(super::super::settings_page::Section::CodexMcp);
        state.codex_mcp.enabled=true;
        state.codex_mcp.report=Report::new(Status::NotConnected,Detail::None);
        state.codex_mcp.fixture=Some(|action,_|{
            assert_eq!(action,Action::Connect);
            if ATTEMPTS.fetch_add(1,Ordering::SeqCst)==0 { Report::new(Status::CheckFailed,Detail::ReadUnconfirmed) }
            else { Report::new(Status::Conflict,Detail::None) }
        });
        state.configure_codex_mcp();
        let deadline=Instant::now()+Duration::from_secs(3);
        while Instant::now()<deadline&&state.codex_mcp.report.status!=Status::Conflict{
            state.poll_codex_mcp();
            if let Some((_,left))=state.codex_mcp.retry_sync {
                state.codex_mcp.retry_sync=Some((Instant::now(),left));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(Instant::now()<deadline,"sync must complete");
        assert_eq!(state.codex_mcp.report.status,Status::Conflict);
        assert!(state.codex_mcp.retry_sync.is_none(),"a conflict never retries a write");
        assert_eq!(ATTEMPTS.load(Ordering::SeqCst),2);
    }

    #[test]
    fn codex_settings_render_actual_configured_and_undefined_tools(){
        let store=crate::store::Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        store.set_desktop_language("ru").unwrap();
        store.record_mcp_tool_started("read_chat_skill").unwrap();
        store.record_mcp_tool_finished("read_chat_skill",false).unwrap();
        store.record_mcp_tool_started("read_chat_skill").unwrap();
        store.record_mcp_tool_finished("read_chat_skill",true).unwrap();
        let usage=store.local_mcp_tool_usage().unwrap();
        assert_eq!(usage["read_chat_skill"].calls,2);
        let mut state=State::new(store,codex_mcp::ENDPOINT.into());
        state.open_settings(super::super::settings_page::Section::CodexMcp);
        state.codex_mcp.enabled=true;
        let mut names=codex_mcp::TOOLS.to_vec();names.push("retired_fixture_tool");
        let raw=format!("[mcp_servers.agent_chat]\nurl='{}'\nenabled=true\nenabled_tools={}\n",codex_mcp::ENDPOINT,serde_json::to_string(&names).unwrap());
        let inspected=codex_mcp::inspect_fixture_toml(&raw);
        assert_eq!(inspected.report.status,Status::UpgradeAvailable);
        state.codex_mcp.report=inspected.report;
        state.codex_mcp.configured_tools=inspected.tools;
        state.codex_mcp.usage=Some(usage);
        let mut rt=rune::Runtime::new(state,super::super::view,(900.,720.),rune::Env::new(true,1.));
        for _ in 0..15{rt.frame(0.016);}
        let known=codex_mcp::configured_tool_description("read_chat_skill").unwrap();
        assert!(!rt.elements().iter().any(|e|e.text.as_deref()==Some(known)),"full text belongs only in expanded detail");
        assert!(rt.elements().iter().any(|e|e.text.as_deref()==Some("Прочитать инструкцию по работе")));
        assert_eq!(rt.elements().iter().find(|e|e.key.as_deref()==Some("codex-tool-usage-0")).unwrap().text.as_deref(),Some("2"));
        assert!(rt.find("codex-tool-usage-detail-0").is_none());
        let geometry=|rt:&rune::Runtime<State>| {
            let r=|key:&str|rt.elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).unwrap().rect;
            let name=r("codex-tool-name-0");let brief=r("codex-tool-brief-0");let usage=r("codex-tool-usage-0");let toggle=r("codex-tool-detail-toggle-0");
            assert!(name[1]+name[3]<=brief[1]+0.5&&name[2]>0.&&brief[2]>0.);
            assert!(usage[0]+usage[2]<=toggle[0]+0.5);
            assert!((usage[1]+usage[3]/2.-toggle[1]-toggle[3]/2.).abs()<=1.5);
        };
        geometry(&rt);
        assert!(rt.find("codex-config-known-heading").is_some());
        assert!(rt.find("codex-mcp-connect").is_some());assert!(rt.find("codex-mcp-verify").is_some());
        // A single native CPU painter for both settled frames. Do not construct
        // a second GPU renderer/device against an already-painted runtime.
        let mut painter=(std::env::var("AGENT_CHAT_FIXTURE_RENDER").ok().as_deref()==Some("1"))
            .then(||rune::render::cpu_boot::CpuPainter::new(1));
        let mut capture=|rt:&mut rune::Runtime<State>,name:&str|{
            let Some(painter)=painter.as_mut() else{return};
            for _ in 0..15{rt.frame(0.016);}
            let file=std::path::PathBuf::from("target").join(name);
            painter.capture_subtree(rt,"kit-root").unwrap().with_rgba(|w,h,bytes|{
                image::save_buffer(&file,bytes,w,h,image::ColorType::Rgba8).unwrap();
            }).unwrap();
        };
        capture(&mut rt,"codex-configured-tools-top.png");
        let [x,y,w,h]=rt.elements().iter().find(|e|e.key.as_deref()==Some("codex-tool-detail-toggle-0")).unwrap().rect;
        rt.pointer_move(x+w/2.,y+h/2.);
        capture(&mut rt,"codex-configured-tools-hover.png");
        let click=|rt:&mut rune::Runtime<State>,key:&str|{
            let [x,y,w,h]=rt.elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).expect(key).rect;
            rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);
            for _ in 0..15{rt.frame(0.016);}
        };
        click(&mut rt,"codex-tool-detail-toggle-0");
        assert!(rt.find("codex-tool-detail-0").is_some());
        assert!(rt.find("codex-tool-usage-detail-0").is_some());
        assert!(rt.elements().iter().any(|e|e.text.as_deref()==Some(known)),"original instruction must be exact catalog text");
        capture(&mut rt,"codex-configured-tools-detail.png");
        click(&mut rt,"codex-tool-detail-toggle-0");
        assert!(rt.find("codex-tool-detail-0").is_none());
        rt.set_viewport((420.,760.),1.);
        for _ in 0..30{rt.frame(0.016);}
        geometry(&rt);
        capture(&mut rt,"codex-configured-tools-narrow.png");
        click(&mut rt,"codex-tool-detail-toggle-0");
        assert!(rt.find("codex-tool-detail-0").is_some());
        assert!(rt.find("codex-tool-usage-detail-0").is_some());
        assert!(rt.elements().iter().any(|e|e.text.as_deref()==Some(known)));
        capture(&mut rt,"codex-configured-tools-narrow-detail.png");
        click(&mut rt,"codex-tool-detail-toggle-0");
        rt.set_viewport((900.,720.),1.);
        for _ in 0..30{rt.frame(0.016);}

        rt.update(|_,tx|tx.scroll_to_instant("settings-scroll-app-settings-codex-mcp",0.,50000.));
        for _ in 0..30{rt.frame(0.016);}
        assert!(rt.find("codex-config-undefined-heading").is_some());
        let item=rt.elements().into_iter().find(|e|e.text.as_deref()==Some("retired_fixture_tool")).unwrap();
        assert!(item.rect[1]>=0. && item.rect[1]+item.rect[3]<=720.,"undefined tool must be reachable by scrolling: {:?}",item.rect);
        assert!(rt.elements().iter().any(|e|e.text.as_deref()==Some("Данная тула не распознана")));
        capture(&mut rt,"codex-configured-tools-bottom.png");
    }

    #[test]
    fn settings_page_has_no_dot_grant_controls_or_copy() {
        let store=crate::store::Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let mut state=State::new(store,codex_mcp::ENDPOINT.into());
        state.open_settings(super::super::settings_page::Section::CodexMcp);
        state.codex_mcp.enabled=true;
        state.codex_mcp.report=Report::new(Status::NotConnected,Detail::None);
        let mut rt=rune::Runtime::new(state,|s:&State,_:&mut rune::Cx<State>|body(s),(545.,680.),rune::Env::new(true,1.));
        for _ in 0..15{rt.frame(0.016);}
        assert!(rt.find("codex-mcp-connect").is_some());
        assert!(rt.find("dot-access-approve").is_none());
        assert!(rt.find("dot-access-fingerprint").is_none());
        assert!(rt.elements().iter().all(|e|e.text.as_deref().is_none_or(|t|!t.to_ascii_lowercase().contains("dot administrator"))));
    }
}
