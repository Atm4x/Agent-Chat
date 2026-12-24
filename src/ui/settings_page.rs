//! Full-window settings workspace. Global settings stay distinct from per-chat access.
use super::*;
use super::action_style::{ChromeControl,ChoiceRole,choice_button,text_button};
use rune_kit::{Placement,headless::Popover,popover};

const NAV_BACKGROUND:&str="#141414";
const NAV_HOVER:&str="#282828";
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Section { General, Access, Signatures, CodexMcp, Speech }
impl Section {
    fn title(self)->&'static str { match self {Self::General=>"General",Self::Access=>"Access",Self::Signatures=>"Signatures",Self::CodexMcp=>"Codex MCP",Self::Speech=>"Speech recognition"} }
    fn icon(self,signature_warning:bool)->Icon {match self{Self::General=>Icon::Gear,Self::Access=>Icon::Key,Self::Signatures=>if signature_warning{Icon::Shield}else{Icon::ShieldVerified},Self::CodexMcp=>Icon::Plug,Self::Speech=>Icon::Microphone}}
    fn key(self)->&'static str {match self{Self::General=>"app-settings-general",Self::Access=>"app-settings-access",Self::Signatures=>"app-settings-signatures",Self::CodexMcp=>"app-settings-codex-mcp",Self::Speech=>"app-settings-speech"}}
    fn subtitle(self)->&'static str {match self{
        Self::General=>"Language and notification preferences.",
        Self::Access=>"Defaults for new conversations. Existing conversations are unchanged.",
        Self::Signatures=>"Manage your device authorization and message signing.",
        Self::CodexMcp=>"Manage the local Codex integration.",
        Self::Speech=>"Dictate text locally; it stays in your draft.",
    }}
}
impl State {
    pub(super) fn open_settings(&mut self,section:Section){
        self.speech.cancel_recording();self.close_controls();
        agent_pool::close_panel(self);
        self.pool_ui.chat_list=false;
        self.pool_ui.chat_menu=false;
        self.pool_ui.sidebar_menu=false;
        self.pool_ui.row_menu=None;
        self.pool_ui.pick_chat=None;
        self.pool_ui.modal=None;
        self.visual.active_popup=None;
        self.pool_ui.remove_hello_binding=None;
        self.pool_ui.settings_page=Some(section);
        self.pool_ui.timeout_picker=false;
        self.error.clear();
        if section==Section::CodexMcp{self.run_codex_mcp(crate::codex_mcp::Action::Inspect);}
        if section==Section::Speech{self.speech.open();}
    }
    pub(super) fn close_settings(&mut self){
        self.pool_ui.remove_hello_binding=None;
        self.pool_ui.settings_page=None;
        self.pool_ui.access_picker=false;
        self.pool_ui.timeout_picker=false;
        self.error.clear();
    }
}
fn body_note(text:&str)->El{l(tr(text),13.,420.,MUTED).wrap().min_w(0.)}
fn surface(body:El)->El{col().w_full().min_w(0.).padding(14.).gap(10.).fill(c(PANEL)).radius(9.).child(body)}
pub(super) fn setting_row(title:&str,description:impl Into<String>,control:El)->El{
    setting_row_toned(title,description,control,false)
}
pub(super) fn setting_row_toned(title:&str,description:impl Into<String>,control:El,warning:bool)->El{
    row().w_full().min_w(0.).items_center().gap(12.)
        .child(col().grow(1.).min_w(0.).gap(3.)
            .child(l(tr(title),14.,650.,INK).wrap())
            .child(l(description.into(),12.,420.,if warning{"#ff858d"}else{MUTED}).wrap().min_w(0.)))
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
        .hover(c("#424242")).press(c("#2b2b2b")).chrome_choice(ChoiceRole::ComboBox).focusable(true).press_on_return().label(tr(help))
        .child(l(tr(label),12.,650.,INK)).child(Icon::Down.draw(13.,MUTED))
}
fn option(label:&str,selected:bool)->El{
    row().w_full().items_center().gap(8.).px(9.).py(7.).min_h(32.).radius(6.)
        .fill(c(if selected{action_style::ACTION_TILE}else{PANEL})).hover(c(if selected{"#414141"}else{"#2e2e2e"})).press(c(action_style::ACTION_TILE))
        .chrome_choice(ChoiceRole::Option).checked(selected).focusable(true).press_on_return().label(tr(label))
        .child(l(tr(label),12.,550.,INK).grow(1.).min_w(0.).wrap())
        .child(row().w(14.).children(selected.then(||Icon::Check.draw(13.,INK))))
}
/// App defaults and per-project access use the same presentation; only the
/// caller's selection, eligibility and owner-authorized effect differ.
pub(super) fn access_combo_trigger(full:bool,key:&str,label:&str)->El{
    let (name,icon)=if full{("Full Access",Icon::ShieldVerified)}else{("Restricted",Icon::Shield)};
    row().items_center().gap(6.).px(10.).py(7.).radius(7.).fill(c(action_style::ACTION_TILE))
        .hover(c("#424242")).press(c("#2b2b2b")).chrome_choice(ChoiceRole::ComboBox).label(tr(label))
        .focusable(true).press_on_return().key(key)
        .child(icon.draw(15.,INK).key(format!("{key}-icon")))
        .child(l(tr(name),12.,650.,INK)).child(Icon::Down.draw(13.,MUTED))
}
pub(super) fn access_combo_option(name:&str,description:&str,icon:Icon,selected:bool)->El{
    row().w_full().gap(9.).items_center()
        .padding(8.).radius(6.).fill(c(if selected{action_style::ACTION_TILE}else{PANEL}))
        .hover(c(if selected{"#414141"}else{"#2e2e2e"})).press(c(action_style::ACTION_TILE))
        .chrome_choice(ChoiceRole::Option).checked(selected).focusable(true).press_on_return().label(tr(name))
        .child(icon.draw(16.,INK).key("access-profile-icon"))
        .child(col().grow(1.).min_w(0.).gap(2.)
            .child(l(tr(name),12.5,700.,INK)).child(l(tr(description),11.,400.,MUTED).wrap()))
        .child(row().w(17.).children(selected.then(||Icon::Check.draw(15.,INK))))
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
                    let result=if let Some(id)=&chat{
                        if s.is_draft_chat(id){s.projects.draft.as_mut().unwrap().timeout=Some(seconds);Ok(())}
                        else{s.store.set_local_shell_timeout(id,seconds)}
                    }else{s.store.set_default_chat_timeout(seconds)};
                    match result{Ok(())=>s.error.clear(),Err(e)=>s.error=e}
                    s.pool_ui.timeout_picker=false;s.refresh();
                })
            }));popover::raised(k,list,8.).fill(c(PANEL))
        }).build(overlays)
}
fn default_access(s:&State,k:&Kit,overlays:&mut Vec<El>)->El{
    let (profile,seconds)=match s.store.default_chat_access(){Ok(v)=>v,Err(e)=>return body_note(&e)};
    let full=profile=="full";
    let trigger=access_combo_trigger(full,"settings-access-picker","Default access level")
        .on_press(|s:&mut State|{s.pool_ui.access_picker=!s.pool_ui.access_picker;s.pool_ui.timeout_picker=false;});
    let picker=Popover::new("settings-default-access-menu").trigger(trigger).open(s.pool_ui.access_picker)
        .role("listbox").has_popup(Some(rune::HasPopup::Listbox)).placement(Placement::BottomEnd).gap(5.)
        .label(tr("Default access level")).on_close(|s:&mut State|s.pool_ui.access_picker=false)
        .content_with(||{
            let list=col().w(310.).padding(6.).gap(3.).children([
                ("restricted","Restricted","Default. Commands stay in the app workspace.",Icon::Shield),
                ("full","Full Access","Windows account rights. No AppContainer.",Icon::ShieldVerified)
            ].into_iter().map(|(value,label,description,icon)|
                access_combo_option(label,description,icon,profile==value).key(format!("settings-profile-{value}")).disabled(value=="full"&&!cfg!(windows)).on_press(move|s:&mut State|{
                    match s.store.set_default_chat_profile(value){Ok(())=>s.error.clear(),Err(e)=>s.error=e}
                    s.pool_ui.access_picker=false;s.refresh();
                })));
            popover::raised(k,list,9.).fill(c(PANEL))
        }).build(overlays);
    col().w_full().gap(10.)
        .child(surface(setting_row("Default access level",tr(if full{"Full uses the Windows account within the new chat's approved profile. If unavailable or write-blocked, the chat stays Restricted."}else{"Commands use the restricted workspace by default."}),picker)))
        .child(surface(setting_row("Command timeout",tr("Maximum local command duration for new chats. Unlimited removes the timer, not cancellation or access checks."),timeout_picker(s,seconds,None,k,overlays))))
}
/// Shared warning predicate for the sidebar and the real authorization
/// control, including a lease that has elapsed between snapshot polls.
pub(super) fn signature_warning(s:&State)->Option<&'static str>{
    let device=&s.pool_ui.snapshot.device;
    let now=crate::approval::now() as i64;
    let expired=device.authorization_expired||device.lease_expires_at.is_some_and(|until|until<=now);
    if s.pin.is_some()&&device.enrolled&&!expired&&device.lease_expires_at.is_some_and(|until|until>now){return None;}
    Some(if !device.enrolled{"Windows Hello is not configured. Open app settings to connect it."}
        else if expired{"Your Windows Hello authorization expired. Open app settings to renew it."}
        else{"Windows Hello is paired but not authorized for this app session."})
}
pub(super) fn signature_warning_badge(key:&str,help:&str)->El{
    col().key(key).size(14.,14.).shrink().radius(7.).fill(c("#d71935"))
        .items_center().justify_center().label(help).help(help)
        .child(l("!",10.,750.,"#ffffff").a11y_hidden())
}
fn selection_row(s:&State,section:Section,compact:bool)->El{
    let selected=s.pool_ui.settings_page==Some(section);
    let label=tr(section.title());
    let warning_label=(section==Section::Signatures).then(||signature_warning(s)).flatten().map(tr);
    let warning=warning_label.is_some();
    let warning_label=warning_label.unwrap_or(label);
    let badge=||signature_warning_badge("settings-signatures-warning",warning_label);
    row().key(section.key()).w_full().min_w(0.).h(38.).radius(7.).px(if compact {7.}else{10.}).gap(9.)
        .items_center().justify_center().fill(c(if selected{action_style::ACTION_TILE}else{NAV_BACKGROUND}))
        .hover(c(if selected{"#414141"}else{NAV_HOVER})).press(c(action_style::ACTION_TILE))
        .chrome_choice(ChoiceRole::Option).checked(selected).focusable(true).press_on_return()
        .label(if warning{format!("{label}: {warning_label}")}else{label.to_owned()}).help(if warning{warning_label}else{label})
        .child(section.icon(warning).draw(18.,if warning{"#ff565f"}else if selected{INK}else{MUTED}).key(match section{Section::Signatures=>"settings-signatures-icon",Section::Access=>"settings-access-icon",_=>"settings-section-icon"}))
        .children((!compact).then(||l(label,13.,if selected{650.}else{500.},if selected{INK}else{MUTED}).grow(1.).min_w(0.).truncate()))
        .children(warning.then(||if compact{badge().absolute(24.,1.)}else{badge()}))
        .on_press(move|s:&mut State|{if s.pool_ui.settings_page!=Some(section){s.open_settings(section);}})
}

#[cfg(test)]
mod tests{
    use super::*;

    #[test]
    fn settings_sidebar_uses_distinct_surfaces_and_signature_warning_keeps_icon(){
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let mut state=State::new(store,"fixture".into());
        state.open_settings(Section::Access);
        state.pin=None;
        state.pool_ui.snapshot.device.enrolled=false;
        let mut rt=rune::Runtime::new(state,super::super::view,(900.,720.),rune::Env::new(true,1.));
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert!(rt.find("settings-signatures-icon").is_some());
        assert!(rt.find("settings-access-icon").is_some());
        assert!(Section::Access.icon(false)==Icon::Key);
        assert!(Section::Signatures.icon(true)==Icon::Shield);
        assert!(Section::Signatures.icon(false)==Icon::ShieldVerified);
        assert!(rt.find("settings-signatures-warning").is_some());
        assert!(rt.find("settings-access-picker-icon").is_some());
        let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
        let sample=|rt:&mut rune::Runtime<State>,painter:&mut rune::render::cpu_boot::CpuPainter,key:&str,x:usize,y:usize|{
            painter.capture_subtree(rt,key).unwrap().with_rgba(|w,h,bytes|{
                assert!(x<w as usize&&y<h as usize);
                let i=(y*w as usize+x)*4;
                [bytes[i],bytes[i+1],bytes[i+2]]
            }).unwrap()
        };
        let nav=sample(&mut rt,&mut painter,"settings-navigation",3,75);
        let content=sample(&mut rt,&mut painter,"settings-shell",550,18);
        assert!(nav[0]<content[0],"left navigation must be darker than right content: {nav:?} vs {content:?}");
        let resting=sample(&mut rt,&mut painter,"app-settings-general",5,15);
        let [x,y,w,h]=rt.elements().iter().find(|e|e.key.as_deref()==Some("app-settings-general")).unwrap().rect;
        rt.pointer_move(x+w/2.,y+h/2.);
        for _ in 0..20{rt.frame(0.016);}
        let hover=sample(&mut rt,&mut painter,"app-settings-general",5,15);
        assert!(hover[0]>resting[0],"inactive sidebar hover must be visible");
        let [x,y,w,h]=rt.elements().iter().find(|e|e.key.as_deref()==Some("settings-access-picker")).unwrap().rect;
        rt.pointer_down(x+w/2.,y+h/2.);rt.pointer_up(x+w/2.,y+h/2.);
        for _ in 0..20{rt.frame(0.016);}
        assert!(rt.find("settings-profile-restricted").is_some());
        assert!(rt.find("settings-profile-full").is_some());
        assert_eq!(rt.elements().iter().filter(|e|!e.exiting&&e.key.as_deref()==Some("access-profile-icon")).count(),2);
    }
    #[test]
    #[cfg(windows)]
    fn native_signature_actions_are_buttons_and_binding_requires_confirmation(){
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let pin=store.pin().unwrap().unwrap();
        let mut s=State::new(store.clone(),"signature fixture".into());
        s.set_ui_language(UiLanguage::Russian);s.open_settings(Section::Signatures);
        s.pool_ui.snapshot.device.fixture=false;
        let mut rt=rune::Runtime::new(s,super::super::view,(900.,720.),rune::Env::new(true,1.));
        let board=rune::clipboard::memory();rt.use_clipboard(&board);
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..24{rt.frame(0.016);}};
        let point=|rt:&rune::Runtime<State>,key:&str|{let [x,y,w,h]=rt.elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).expect(key).rect;(x+w/2.,y+h/2.)};
        let click=|rt:&mut rune::Runtime<State>,key:&str|{let (x,y)=point(rt,key);rt.pointer_move(x,y);rt.pointer_down(x,y);rt.pointer_up(x,y);settle(rt);};
        let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
        let mut sample=|rt:&mut rune::Runtime<State>,key:&str|painter.capture_subtree(rt,key).unwrap().with_rgba(|w,h,b|{let i=(h as usize/2*w as usize+4)*4;[b[i],b[i+1],b[i+2]]}).unwrap();
        let capture=|rt:&mut rune::Runtime<State>,name:&str|{
            if let Some(dir)=std::env::var_os("AGENT_CHAT_SETTINGS_PNG_DIR"){
                let mut p=rune::render::cpu_boot::CpuPainter::new(1);
                p.capture_subtree(rt,"kit-root").unwrap().with_rgba(|w,h,b|image::save_buffer(std::path::Path::new(&dir).join(name),b,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
            }
        };
        settle(&mut rt);rt.pointer_move(0.,0.);settle(&mut rt);
        capture(&mut rt,"signature-buttons-rest.png");
        for key in ["global-device-authorize","global-device-revoke-lease","global-device-copy-fingerprint","global-device-remove-binding"]{
            let rest=sample(&mut rt,key);
            assert!(rest[0]>40,"button cannot blend with settings panel: {key}: {rest:?}");
            if key.ends_with("remove-binding"){assert!(rest[0]>rest[1]+24&&rest[0]>rest[2]+20,"danger must be red at rest");}
            let (x,y)=point(&rt,key);rt.pointer_move(x,y);settle(&mut rt);
            assert_eq!(rt.cursor(),rune::Cursor::Pointer,"{key}");
            let hover=sample(&mut rt,key);assert!(hover[0]>rest[0],"visible hover for {key}: {rest:?} -> {hover:?}");
            if key.ends_with("remove-binding"){capture(&mut rt,"signature-buttons-hover.png");}
            rt.pointer_down(x,y);settle(&mut rt);let pressed=sample(&mut rt,key);assert_ne!(pressed,hover,"pressed feedback for {key}");
            // Release outside; verify press does not accidentally invoke actions.
            rt.pointer_move(0.,0.);rt.pointer_up(0.,0.);settle(&mut rt);
        }
        click(&mut rt,"global-device-copy-fingerprint");assert_eq!(board.text().as_deref().map(String::as_str),Some(pin.fingerprint().as_str()));
        click(&mut rt,"global-device-remove-binding");assert!(rt.state.pool_ui.remove_hello_binding.is_some());assert_eq!(store.pin().unwrap(),Some(pin.clone()));
        assert!(!rt.state.hello_job.busy());capture(&mut rt,"signature-remove-confirmation.png");
        click(&mut rt,"hello-binding-cancel");assert!(rt.state.pool_ui.remove_hello_binding.is_none());assert_eq!(store.pin().unwrap(),Some(pin.clone()));assert!(!rt.state.hello_job.busy());assert!(rt.state.error.is_empty());
        click(&mut rt,"global-device-remove-binding");
        // Offscreen runtime has no active process window; the exact existing
        // platform gate is reached only after explicit acceptance and fails closed.
        assert!(crate::owner_platform::capture_parent().is_err());
        click(&mut rt,"hello-binding-accept");assert!(rt.state.pool_ui.remove_hello_binding.is_none());
        assert_eq!(rt.state.error,"No active Agent Chat window");assert_eq!(store.pin().unwrap(),Some(pin.clone()));
        rt.update(|s,_|s.error.clear());settle(&mut rt);
        click(&mut rt,"global-device-revoke-lease");assert!(store.pool_snapshot().unwrap().device.lease_expires_at.is_none());assert_eq!(store.pin().unwrap(),Some(pin));
    }

    #[test]
    fn native_signature_action_warning_tracks_device_authorization(){
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let mut state=State::new(store.clone(),"signature fixture".into());
        state.set_ui_language(UiLanguage::Russian);
        state.open_settings(Section::Signatures);
        let mut rt=rune::Runtime::new(state,super::super::view,(900.,720.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>| {rt.frame(0.016);rt.settle_all();rt.frame(0.016);};
        let rect=|rt:&rune::Runtime<State>,key:&str|rt.elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some(key)).map(|e|e.rect);
        let marker=|rt:&rune::Runtime<State>,action:&str|{
            let badge=rect(rt,"global-device-authorization-warning").expect("action-specific warning");
            let button=rect(rt,action).expect("existing authorization action");
            assert!(badge[0]+badge[2]<=button[0]+0.5&&button[0]-badge[0]-badge[2]<=10.,"warning belongs beside authorization action: {badge:?}, {button:?}");
            assert!((badge[1]+badge[3]/2.-button[1]-button[3]/2.).abs()<=1.);
            assert!(rect(rt,"settings-signatures-warning").is_some());
        };
        let capture=|rt:&mut rune::Runtime<State>,name:&str|{
            if let Some(dir)=std::env::var_os("AGENT_CHAT_SETTINGS_PNG_DIR"){
                let mut painter=rune::render::cpu_boot::CpuPainter::new(2);
                painter.capture_subtree(rt,"settings-shell").unwrap().with_rgba(|w,h,bytes|
                    image::save_buffer(std::path::Path::new(&dir).join(name),bytes,w,h,image::ColorType::Rgba8).unwrap()).unwrap();
            }
        };
        let icon_pixels=|rt:&mut rune::Runtime<State>|{
            let mut painter=rune::render::cpu_boot::CpuPainter::new(2);
            painter.capture_subtree(rt,"settings-signatures-icon").unwrap().with_rgba(|_,_,bytes|bytes.to_vec()).unwrap()
        };
        settle(&mut rt);
        assert!(signature_warning(&rt.state).unwrap().contains("not configured"));
        marker(&rt,"global-device-enroll");
        let warning_icon=icon_pixels(&mut rt);
        capture(&mut rt,"settings-signatures-unpaired.png");
        // Test the production state transitions against an actual synthetic
        // lease. The fixture flag alone is cleared in the view to exercise
        // the ordinary Windows Hello action row; never invoke OS enrollment.
        store.authorize_synthetic_owner_for_acceptance();
        rt.update(|s,_|{s.refresh();s.pool_ui.snapshot.device.fixture=false;});settle(&mut rt);
        assert!(rt.state.pin.is_some()&&rt.state.pool_ui.snapshot.device.enrolled);
        assert!(signature_warning(&rt.state).is_none());
        assert!(rect(&rt,"global-device-authorize").is_some());
        assert!(rect(&rt,"settings-signatures-warning").is_none());
        assert!(rect(&rt,"global-device-authorization-warning").is_none());
        let verified_icon=icon_pixels(&mut rt);
        assert_ne!(warning_icon,verified_icon,"actual rendered shield changes with authorization");
        capture(&mut rt,"settings-signatures-authorized.png");

        store.expire_synthetic_device_for_acceptance();
        rt.update(|s,_|{s.refresh();s.pool_ui.snapshot.device.fixture=false;});settle(&mut rt);
        assert!(signature_warning(&rt.state).unwrap().contains("expired"));
        marker(&rt,"global-device-authorize");
        capture(&mut rt,"settings-signatures-expired.png");
        rt.set_viewport((408.,760.),1.);settle(&mut rt);
        marker(&rt,"global-device-authorize");
        let button=rect(&rt,"global-device-authorize").unwrap();
        assert!(button[0]+button[2]<=408.5,"narrow action stays in settings viewport: {button:?}");
        capture(&mut rt,"settings-signatures-expired-narrow.png");

        store.revoke_pool_device_access().unwrap();
        rt.update(|s,_|{s.refresh();s.pool_ui.snapshot.device.fixture=false;});settle(&mut rt);
        assert!(signature_warning(&rt.state).unwrap().contains("paired but not authorized"));
        marker(&rt,"global-device-authorize");
        capture(&mut rt,"settings-signatures-revoked-narrow.png");
    }

}
pub(super) fn view(s:&State,section:Section,width:f32,k:&Kit,overlays:&mut Vec<El>)->El{
    let compact=width<570.;
    let nav=col().key("settings-navigation").w(if compact{55.}else{212.}).shrink().h_full().padding(if compact{7.}else{13.}).gap(5.).fill(c(NAV_BACKGROUND))
        .child(row().key("settings-back").w_full().h(35.).radius(7.).px(if compact{6.}else{9.}).gap(8.).items_center().justify_center()
            .hover(c(NAV_HOVER)).press(c(action_style::ACTION_TILE)).chrome_button().focusable(true).press_on_return().label(tr("Back to chats")).help(tr("Back to chats"))
            .child(Icon::Chat.draw(18.,INK))
            .children((!compact).then(||l(tr("Back to chats"),13.,600.,INK).grow(1.).min_w(0.).truncate()))
            .on_press(|s:&mut State|s.close_settings()))
        .child(col().key("settings-nav-divider").h(1.).w_full().fill(c(EDGE)))
        .children((!compact).then(||l(tr("App settings"),11.,650.,MUTED).key("settings-nav-heading").px(9.).pt(12.).pb(4.)))
        .children([Section::General,Section::Access,Section::Signatures,Section::CodexMcp,Section::Speech].into_iter().map(|page|selection_row(s,page,compact)));
    if section==Section::Signatures{agent_pool::hello_binding_confirmation(s,k,overlays);}
    let content=match section{
        Section::General=>general(s),
        Section::Access=>default_access(s,k,overlays),
        Section::Signatures=>surface(agent_pool::global_device_settings(s)),
        Section::CodexMcp=>surface(codex_mcp_settings::body(s)),
        Section::Speech=>speech_ui::settings(s),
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
