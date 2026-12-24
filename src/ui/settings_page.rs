//! Full-window settings workspace. Global settings stay distinct from per-chat access.
use super::*;
use super::action_style::{ChromeControl,HoverSkin,ChoiceRole,choice_button,text_button};
use rune_kit::{Placement,headless::Popover,popover};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Section { General, Access, Signatures, CodexMcp }
impl Section {
    fn title(self)->&'static str { match self {Self::General=>"General",Self::Access=>"Access",Self::Signatures=>"Signatures",Self::CodexMcp=>"Codex MCP"} }
    fn icon(self)->Icon {match self{Self::General=>Icon::Gear,Self::Access=>Icon::Shield,Self::Signatures=>Icon::ShieldVerified,Self::CodexMcp=>Icon::Plug}}
    fn key(self)->&'static str {match self{Self::General=>"app-settings-general",Self::Access=>"app-settings-access",Self::Signatures=>"app-settings-signatures",Self::CodexMcp=>"app-settings-codex-mcp"}}
    fn subtitle(self)->&'static str {match self{
        Self::General=>"Language and notification preferences.",
        Self::Access=>"Defaults for new conversations. Existing conversations are unchanged.",
        Self::Signatures=>"Manage your device authorization and message signing.",
        Self::CodexMcp=>"Manage the local Codex integration.",
    }}
}
impl State {
    pub(super) fn open_settings(&mut self,section:Section){
        self.close_controls();
        agent_pool::close_panel(self);
        self.pool_ui.chat_list=false;
        self.pool_ui.chat_menu=false;
        self.pool_ui.sidebar_menu=false;
        self.pool_ui.row_menu=None;
        self.pool_ui.pick_chat=None;
        self.pool_ui.modal=None;
        self.visual.active_popup=None;
        self.pool_ui.settings_page=Some(section);
        self.pool_ui.timeout_picker=false;
        self.error.clear();
        if section==Section::CodexMcp{self.run_codex_mcp(crate::codex_mcp::Action::Inspect);}
    }
    pub(super) fn close_settings(&mut self){
        self.pool_ui.settings_page=None;
        self.pool_ui.access_picker=false;
        self.pool_ui.timeout_picker=false;
        self.error.clear();
    }
}
fn body_note(text:&str)->El{l(tr(text),13.,420.,MUTED).wrap().min_w(0.)}
fn surface(body:El)->El{col().w_full().min_w(0.).padding(14.).gap(10.).fill(c(PANEL)).radius(9.).child(body)}
pub(super) fn setting_row(title:&str,description:impl Into<String>,control:El)->El{
    row().w_full().min_w(0.).items_center().gap(12.)
        .child(col().grow(1.).min_w(0.).gap(3.)
            .child(l(tr(title),14.,650.,INK).wrap())
            .child(l(description.into(),12.,420.,MUTED).wrap().min_w(0.)))
        .child(control.shrink_by(0.))
}
fn general(s:&State)->El{
    let language=row().w(139.).gap(5.).items_center().children([(UiLanguage::English,"English"),(UiLanguage::Russian,"Русский")].into_iter().map(|(language,label)|
        choice_button(label,s.language==language).key(format!("ui-language-{}",language.code()))
            .on_press(move|s:&mut State|s.set_ui_language(language))));
    col().w_full().gap(10.)
        .child(surface(setting_row("App language",tr("Interface language."),language)))
        .child(surface(setting_row("Notification sound",tr("Play a sound when a turn completes."),
            text_button(if s.store.desktop_sound(){"On"}else{"Off"},s.store.desktop_sound()).key("settings-sound")
                .on_press(|s:&mut State|s.store.set_desktop_sound(!s.store.desktop_sound())))))
}
const TIMEOUT_CHOICES:&[(u64,&str)]=&[(600,"10 min"),(1800,"30 min"),(3600,"60 min"),(7200,"120 min"),(14400,"240 min"),(0,"Unlimited")];
fn timeout_label(value:u64)->&'static str{TIMEOUT_CHOICES.iter().find(|x|x.0==value).map_or("Unknown",|x|x.1)}
fn combo(label:&str,key:&str,help:&str)->El{
    row().key(key).min_w(88.).items_center().justify_between().gap(7.).px(10.).py(7.).radius(7.).fill(c(action_style::ACTION_TILE))
        .chrome_hover(HoverSkin::Pressable).chrome_choice(ChoiceRole::ComboBox).focusable(true).press_on_return().label(tr(help))
        .child(l(tr(label),12.,650.,INK)).child(Icon::Down.draw(13.,MUTED))
}
fn option(label:&str,selected:bool)->El{
    row().w_full().items_center().gap(8.).px(9.).py(7.).min_h(32.).radius(6.)
        .fill(c(if selected{action_style::ACTION_TILE}else{PANEL})).chrome_hover(HoverSkin::Row)
        .chrome_choice(ChoiceRole::Option).checked(selected).focusable(true).press_on_return().label(tr(label))
        .child(l(tr(label),12.,550.,INK).grow(1.).min_w(0.).wrap())
        .child(row().w(14.).children(selected.then(||Icon::Check.draw(13.,INK))))
}
pub(super) fn timeout_picker(s:&State,value:u64,chat:Option<&str>,k:&Kit,overlays:&mut Vec<El>)->El{
    let prefix=if chat.is_some(){"managed"}else{"settings"};
    let key=format!("{prefix}-timeout-picker");
    let trigger=combo(timeout_label(value),&key,"Command timeout").on_press(|s:&mut State|{
        s.pool_ui.timeout_picker=!s.pool_ui.timeout_picker;s.pool_ui.access_picker=false;
    });
    Popover::new(format!("{prefix}-timeout-menu")).trigger(trigger).open(s.pool_ui.timeout_picker)
        .role("listbox").has_popup(Some(rune::HasPopup::Listbox)).placement(Placement::BottomEnd).gap(5.)
        .label(tr("Command timeout")).on_close(|s:&mut State|s.pool_ui.timeout_picker=false)
        .content_with(||{
            let list=col().key(format!("{prefix}-timeout-options")).w(145.).padding(5.).gap(3.).children(TIMEOUT_CHOICES.iter().copied().map(|(seconds,label)|{
                let chat=chat.map(str::to_owned);
                option(label,value==seconds).key(format!("{prefix}-timeout-{seconds}")).on_press(move|s:&mut State|{
                    let result=if let Some(id)=&chat{s.store.set_local_shell_timeout(id,seconds)}else{s.store.set_default_chat_timeout(seconds)};
                    match result{Ok(())=>s.error.clear(),Err(e)=>s.error=e}
                    s.pool_ui.timeout_picker=false;s.refresh();
                })
            }));popover::raised(k,list,8.).fill(c(PANEL))
        }).build(overlays)
}
fn default_access(s:&State,k:&Kit,overlays:&mut Vec<El>)->El{
    let (profile,seconds)=match s.store.default_chat_access(){Ok(v)=>v,Err(e)=>return body_note(&e)};
    let full=profile=="full";
    let trigger=combo(if full{"Full Access"}else{"Restricted"},"settings-access-picker","Default access level")
        .on_press(|s:&mut State|{s.pool_ui.access_picker=!s.pool_ui.access_picker;s.pool_ui.timeout_picker=false;});
    let picker=Popover::new("settings-default-access-menu").trigger(trigger).open(s.pool_ui.access_picker)
        .role("listbox").has_popup(Some(rune::HasPopup::Listbox)).placement(Placement::BottomEnd).gap(5.)
        .label(tr("Default access level")).on_close(|s:&mut State|s.pool_ui.access_picker=false)
        .content_with(||{
            let list=col().w(178.).padding(5.).gap(3.).children([("restricted","Restricted"),("full","Full Access")].into_iter().map(|(value,label)|
                option(label,profile==value).key(format!("settings-profile-{value}")).disabled(value=="full"&&!cfg!(windows)).on_press(move|s:&mut State|{
                    match s.store.set_default_chat_profile(value){Ok(())=>s.error.clear(),Err(e)=>s.error=e}
                    s.pool_ui.access_picker=false;s.refresh();
                })));
            popover::raised(k,list,8.).fill(c(PANEL))
        }).build(overlays);
    col().w_full().gap(10.)
        .child(surface(setting_row("Default access level",tr(if full{"Full uses the Windows account within the new chat's approved profile. If unavailable or write-blocked, the chat stays Restricted."}else{"Commands use the restricted workspace by default."}),picker)))
        .child(surface(setting_row("Command timeout",tr("Maximum local command duration for new chats. Unlimited removes the timer, not cancellation or access checks."),timeout_picker(s,seconds,None,k,overlays))))
}
fn selection_row(s:&State,section:Section,compact:bool)->El{
    let selected=s.pool_ui.settings_page==Some(section);
    let label=tr(section.title());
    row().key(section.key()).w_full().min_w(0.).h(38.).radius(7.).px(if compact {7.}else{10.}).gap(9.)
        .items_center().justify_center().fill(c(if selected{action_style::ACTION_TILE}else{PANEL}))
        .chrome_hover(HoverSkin::Row).chrome_choice(ChoiceRole::Option).checked(selected).focusable(true).press_on_return()
        .label(label).help(label)
        .child(section.icon().draw(18.,if selected{INK}else{MUTED}))
        .children((!compact).then(||l(label,13.,if selected{650.}else{500.},if selected{INK}else{MUTED}).grow(1.).min_w(0.).truncate()))
        .on_press(move|s:&mut State|{if s.pool_ui.settings_page!=Some(section){s.open_settings(section);}})
}
pub(super) fn view(s:&State,section:Section,width:f32,k:&Kit,overlays:&mut Vec<El>)->El{
    let compact=width<570.;
    let nav=col().key("settings-navigation").w(if compact{55.}else{212.}).shrink().h_full().padding(if compact{7.}else{13.}).gap(5.).fill(c(PANEL))
        .child(row().key("settings-back").w_full().h(35.).radius(7.).px(if compact{6.}else{9.}).gap(8.).items_center().justify_center()
            .chrome_hover(HoverSkin::Pressable).chrome_button().focusable(true).press_on_return().label(tr("Back to chats")).help(tr("Back to chats"))
            .child(Icon::Chat.draw(18.,INK))
            .children((!compact).then(||l(tr("Back to chats"),13.,600.,INK).grow(1.).min_w(0.).truncate()))
            .on_press(|s:&mut State|s.close_settings()))
        .child(col().key("settings-nav-divider").h(1.).w_full().fill(c(EDGE)))
        .children((!compact).then(||l(tr("App settings"),11.,650.,MUTED).key("settings-nav-heading").px(9.).pt(12.).pb(4.)))
        .children([Section::General,Section::Access,Section::Signatures,Section::CodexMcp].into_iter().map(|page|selection_row(s,page,compact)));
    let content=match section{
        Section::General=>general(s),
        Section::Access=>default_access(s,k,overlays),
        Section::Signatures=>surface(agent_pool::global_device_settings(s)),
        Section::CodexMcp=>surface(codex_mcp_settings::body(s)),
    };
    let page=col().key(format!("settings-scroll-{}",section.key())).w_full().grow(1.).min_w(0.).min_h(0.).items_center().scroll(ScrollSpec{stick_bottom:false})
        .child(col().key(format!("settings-content-{}",section.key())).w_full().max_w(720.).min_w(0.).px(if compact{14.}else{32.}).py(if compact{22.}else{38.}).gap(14.)
            .child(col().key("settings-page-heading").gap(5.).child(l(tr(section.title()),24.,680.,INK).wrap()).child(body_note(section.subtitle())))
            .child(content.key(format!("settings-section-{}",section.key())))
            .children((!s.error.is_empty()).then(||row().key("settings-section-error").w_full().min_w(0.).items_center().gap(6.)
                .child(l(&s.error,12.,500.,"#f0a8a9").grow(1.).min_w(0.).wrap())
                .child(text_button(tr("Dismiss"),false).on_press(|s:&mut State|s.error.clear())))));
    row().key("settings-shell").w_full().h_full().min_w(0.).fill(c(BG)).child(nav)
        .child(col().key("settings-nav-rail").w(1.).h_full().fill(c(EDGE))).child(page)
}
