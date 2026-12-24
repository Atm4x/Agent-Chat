use crate::ui::action_style::{ChromeControl,HoverSkin};
use super::*;
use rune_kit::{Menu, MenuItem, Placement, headless::Popover, popover};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Project,
    Access,
    Activity,
    Settings,
}
impl Tab {
    fn label(self) -> &'static str {
        match self {
            Self::Project => tr("Project"),
            Self::Access => tr("Access"),
            Self::Activity => tr("Activity"),
            Self::Settings => tr("Settings"),
        }
    }
}
fn separator() -> El {
    col().w_full().h(1.).fill(c(EDGE))
}
fn heading(title: &str) -> El {
    l(title, 12., 600., INK)
}
fn note(text: impl Into<String>) -> El {
    l(text, 11.5, 400., MUTED).wrap()
}
fn action(text: &str) -> El {
    col()
        .px(9.)
        .py(6.)
        .radius(6.)
        .chrome_hover(HoverSkin::Edge)
        .chrome_button()
        .focusable(true)
        .child(l(text, 12., 550., INK))
}
pub(super) fn quiet_button(title: impl Into<String>) -> El {
    row()
        .min_h(30.)
        .min_w(0.)
        .px(7.)
        .gap(5.)
        .items_center()
        .radius(7.)
        .chrome_hover(HoverSkin::Row)
        .press(c(EDGE))
        .chrome_button()
        .focusable(true)
        .label(title)
}

pub(super) fn menu_item(icon: Icon, title: impl Into<String>) -> El {
    let title = title.into();
    quiet_button(title.clone())
        .w_full()
        .gap(8.)
        .child(icon.draw(16., MUTED))
        .child(l(title, 12.5, 475., INK).truncate().min_w(0.))
}


pub(super) fn sidebar(s: &State, narrow: bool, k: &Kit, layer: &mut Vec<El>) -> El {
    let base = col()
        .h_full()
        .min_h(0.)
        .px(9.)
        .pt(12.)
        .pb(10.)
        .gap(9.)
        .fill(c(SURFACE));
    let base = if narrow {
        base.w_full()
    } else {
        base.w(272.).shrink()
    };
    let needle = s.pool_ui.sidebar_filter.text.trim().to_lowercase();
    let filtering = s.pool_ui.sidebar_search && !needle.is_empty();
    let matching = s.agents.iter().filter(|a| {
        if a.archived != s.pool_ui.show_archived {
            return false;
        }
        !filtering
            || a.name.to_lowercase().contains(&needle)
            || a.project_root
                .as_deref()
                .is_some_and(|root| s.projects.catalog.iter().find(|p|p.root==root).is_some_and(|p|p.title.to_lowercase().contains(&needle)) || project_name(root).to_lowercase().contains(&needle))
    });

    let mut list = col()
        .key("conversation-list")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .gap(1.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if s.pool_ui.show_archived {
        list = list.child(side_heading(tr("Archived chats"))).children(
            matching
                .clone()
                .map(|a| tab(s, a, Some(&a.id) == s.active.as_ref(), false, k)),
        );
    } else {
        let direct = matching.clone().filter(|a| a.is_main || s.is_leader_chat(&a.id) || a.project_root.is_none());
        list=list.child(row().key("sidebar-projects-heading").w_full().items_center().gap(4.)
            .child(side_heading(tr("Projects")).grow(1.))
            .child(Icon::Plus.button_sized(tr("Add project"),25.,15.).key("sidebar-add-project").press_on_return().on_press(|s:&mut State|s.new_project())));
        for p in &s.projects.catalog {
            let root=p.root.as_str();
            let chats=matching.clone().filter(|a|!a.is_main&&!s.is_leader_chat(&a.id)&&a.project_root.as_deref()==Some(root)).collect::<Vec<_>>();
            if filtering&&chats.is_empty()&&!p.title.to_lowercase().contains(&needle){continue;}
            let opened = filtering || !s.pool_ui.collapsed_projects.contains(root);
            let name = p.title.as_str();
            let edit_id=p.id.clone();
            let toggle_root = root.to_owned();
            let compose_root = root.to_owned();
            let compose = tr("New chat in project");
            list = list
                .child(
                    row()
                        .key(format!("chat-project-row-{root}"))
                        .w_full()
                        .min_w(0.)
                        .h(30.)
                        .items_center()
                        .gap(1.)
                        .pr(3.)
                        .radius(7.)
                        .chrome_hover(HoverSkin::Row)
                        .hover_group()
                        .child(
                            row()
                                .key(format!("chat-project-{root}"))
                                .grow(1.)
                                .min_w(0.)
                                .h_full()
                                .items_center()
                                .gap(8.)
                                .px(7.)
                                .radius(7.)
                                .press(c(EDGE))
                                .chrome_button()
                                .focusable(true)
                                .press_on_return()
                                .expanded(opened)
                                .label(format!(
                                    "{}: {name}",
                                    tr(if opened {
                                        "Collapse project"
                                    } else {
                                        "Expand project"
                                    })
                                ))
                                .help(root)
                                .child(
                                    (if opened {
                                        Icon::FolderOpen
                                    } else {
                                        Icon::Folder
                                    })
                                    .draw(16., MUTED)
                                    .a11y_hidden(),
                                )
                                .child(l(name, 12.5, 570., INK).truncate().grow(1.).min_w(0.))
                                .on_press(move |s: &mut State| {
                                    if !s.pool_ui.collapsed_projects.remove(&toggle_root) {
                                        s.pool_ui.collapsed_projects.insert(toggle_root.clone());
                                    }
                                }),
                        )
                        .child(Icon::More.button_sized(tr("Project settings"),23.,14.).key(format!("project-settings-{}",p.id))
                            .group_opacity(0.65,1.).focus_ring(1.,-1.,c(MUTED)).press_on_return().on_press(move|s:&mut State|s.edit_project(&edit_id)))
                        .child(
                            // The single focusable action stays mounted and inside the row's
                            // hover group; only paint changes, never the label's available width.
                            Icon::NewChat
                                .button_sized(compose, 23., 14.)
                                .key(format!("chat-project-compose-{root}"))
                                .label(format!("{compose}: {name}"))
                                .group_opacity(0.65, 1.)
                                .focus_ring(1., -1., c(MUTED))
                                .press_on_return()
                                .on_press(move |s: &mut State| {
                                    s.new_chat_in_project(&compose_root)
                                }),
                        ),
                )
                .children((opened&&!chats.is_empty()).then(|| {
                    col().w_full().gap(1.).pb(6.).children(
                        chats
                            .into_iter()
                            .map(|a| tab(s, a, Some(&a.id) == s.active.as_ref(), true, k)),
                    )
                }));
        }
        list=list.child(side_heading(tr("Chats")).key("sidebar-chats-heading").pt(13.))
            .children(direct.map(|a|tab(s,a,Some(&a.id)==s.active.as_ref(),false,k)));
    }
    if filtering && matching.clone().next().is_none() && (s.pool_ui.show_archived||!s.projects.catalog.iter().any(|p|p.title.to_lowercase().contains(&needle))) {
        list = list.child(l(tr("No matching chats"), 12., 420., MUTED).px(8.).py(5.));
    }
    let top = if s.pool_ui.show_archived {
        quiet_button(tr("Back to chats"))
            .key("close-chat-archive")
            .gap(7.)
            .child(Icon::Archive.draw(17., MUTED))
            .child(l(tr("Back to chats"), 13., 550., INK))
            .on_press(|s: &mut State| s.pool_ui.show_archived = false)
    } else {
        quiet_button(tr("New chat"))
            .key("pool-new-chat")
            .gap(7.)
            .child(Icon::NewChat.draw(17., MUTED))
            .child(l(tr("New chat"), 13., 550., INK))
            .on_press(|s: &mut State| s.open_new_chat())
    };
    base.child(
        row()
            .w_full()
            .items_center()
            .gap(2.)
            .child(top.grow(1.).min_w(0.))
            .child(super::global_search::launcher(s))
            .child(sidebar_actions(s, k, layer))
            .children(narrow.then(|| {
                Icon::Close
                    .button(tr("Close chats"))
                    .key("close-narrow-chats")
                    .on_press(|s: &mut State| s.pool_ui.chat_list = false)
            })),
    )
    .children(s.pool_ui.sidebar_search.then(|| {
        row()
            .w_full()
            .items_center()
            .gap(4.)
            .radius(7.)
            .px(7.)
            .py(2.)
            .fill(c(PANEL))
            .child(Icon::Search.draw(15., MUTED))
            .child(
                text_input(
                    &s.pool_ui.sidebar_filter,
                    TextStyle::new(12.5, 450.).lh(20.),
                )
                .key("sidebar-chat-filter")
                .label(tr("Filter chat titles"))
                .grow(1.)
                .min_w(0.)
                .color(c(INK))
                .placeholder(tr("Filter chats"), c(DIM))
                .on_edit(|s: &mut State| &mut s.pool_ui.sidebar_filter),
            )
    }))
    .child(list)
    .child(
        quiet_button(tr("App settings"))
            .key("app-settings")
            .w_full()
            .gap(7.)
            .child(Icon::Gear.draw(16., MUTED))
            .child(l(tr("App settings"), 12., 500., MUTED))
            .on_press(|s: &mut State| {
                agent_pool::close_panel(s);
                s.open_settings(super::settings_page::Section::General);
            }),
    )
}
fn side_heading(label: &str) -> El {
    l(label, 11., 600., DIM).px(7.).pt(4.).pb(4.)
}
fn project_name(root: &str) -> &str {
    std::path::Path::new(root)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(root)
}

pub(super) fn header(
    s: &State,
    selected: Option<&Agent>,
    narrow: bool,
    viewport:(f32,f32),
    k: &Kit,
    layer: &mut Vec<El>,
) -> El {
    let compact = narrow;
    let name = selected
        .map(|a| {
            if s.is_leader_chat(&a.id) && a.name == "Leader" {
                tr("Leader")
            } else {
                a.name.as_str()
            }
        })
        .unwrap_or_else(|| if s.active_draft().is_some(){""}else{tr("No conversation")});
    let status = selected.map(|a| {
        let line = row().min_w(0.).items_center().gap(5.);
        if a.managed {
            let agent = s
                .pool_slot_for_chat(&a.id)
                .or_else(|| s.pool_launch_for_chat(&a.id));
            line.children(agent.map(|p| {
                l(crate::pool::model_label(&p.model), 11.5, 540., ACCENT)
                    .truncate()
                    .min_w(0.)
            }))
            .child(agent_pool::managed_header_status(s, a))
        } else if a.steering_paused {
            line.child(l(tr("Writes paused"), 11.5, 550., "#e0bd88").truncate())
        } else if a.pending_inbox > 0 {
            line.child(
                l(
                    format!("{} {}", a.pending_inbox, tr("pending")),
                    11.5,
                    500.,
                    MUTED,
                )
                .truncate(),
            )
        } else {
            line.child(presence_dot(Some(a)))
                .child(l(tr(presence(a).0), 11.5, 450., MUTED).truncate().min_w(0.))
        }
    });
    let title = l(name, if compact { 14. } else { 15. }, 650., INK)
        .truncate()
        .min_w(0.);
    let actions = (!s.active_draft().is_some()).then(||chat_actions(s, selected, narrow, k, layer));
    let base = row()
        .key("chat-header")
        .w_full()
        .h(49.)
        .shrink()
        .px(if narrow { 9. } else { 19. })
        .gap(4.)
        .items_center()
        .fill(c(BG))
        .children(narrow.then(|| {
            Icon::Panel
                .button(tr("Open chats"))
                .key("pool-mobile-chats")
                .on_press(|s: &mut State| {
                    s.close_controls();
                    s.pool_ui.pick_chat = None;
                    s.pool_ui.chat_menu = false;
                    s.pool_ui.row_menu = None;
                    s.pool_ui.sidebar_menu = false;
                    agent_pool::close_panel(s);
                    s.pool_ui.chat_list = !s.pool_ui.chat_list;
                })
        }));
    let base = if compact {
        base.child(col().grow(1.).min_w(0.).child(title).children(status))
            .children(actions)
    } else {
        base.child(title)
            .children(actions)
            .child(spacer().grow(1.))
            .children(status)
    };
    base.children(selected.map(|a|goal_plan::header_button(s,&a.id,viewport,layer)))
        .children(selected.map(|a|artifacts::header_button(s,&a.id,k,layer)))
        .children(selected.map(|a|super::changes::header(s,&a.id)))
        .children(selected.map(|_|super::history_search_button(s,viewport,k,layer)))
        .child(agent_pool::pool_toggle(s))
}

fn action_row(icon: Icon, label: &str, key: &str) -> MenuItem {
    MenuItem::new(tr(label))
        .key(key)
        .lead(icon.draw(16., MUTED))
}
fn chat_menu_entries(mut menu: Menu, s: &State, a: &Agent, header: bool) -> Menu {
    use agent_pool::{Form, SessionScope};
    let chat = &a.id;
    let slot = s.pool_slot_for_chat(chat);
    let start = s.pool_launch_for_chat(chat);
    let blocked = a.managed && (slot.is_some() || start.is_some());
    if a.managed && !a.is_main && !a.archived {
        let (id, name) = (chat.clone(), a.name.clone());
        menu = menu.item(
            action_row(Icon::Edit, tr("Rename chat…"), "chat-rename")
                .access_key('R')
                .on_select(move |s: &mut State| {
                    s.pool_ui.name.replace_text(&name);
                    s.open_pool_form(Form::Rename { chat: id.clone() });
                }),
        );
    }
    if a.managed&&!a.is_main&&!a.archived&&!s.is_leader_chat(chat){
        let id=chat.clone();menu=menu.item(action_row(Icon::Folder,tr("Move chat to project"),"chat-move-project")
            .on_select(move|s:&mut State|s.move_project_dialog(&id)));
    }
    if let Some(slot) = slot
        && let Some(assignment) = slot.assignment_id.clone()
    {
        let mut section = menu
            .separator_keyed("chat-session-start")
            .group_label(tr("Agent session"));
        let enabled = matches!(slot.phase.as_str(), "connected" | "reconcile")
            && slot.stop_phase.is_none()
            && !slot.replacement_in_progress;
        let scope = SessionScope {
            chat: chat.clone(),
            assignment,
        };
        for (icon, label, key, kind) in [
            (
                Icon::Restore,
                tr("Restore session…"),
                "chat-restore-session",
                "restore",
            ),
            (
                Icon::Reset,
                tr("Reset session…"),
                "chat-reset-session",
                "reset",
            ),
        ] {
            if kind == "restore" && !slot.stale && slot.phase != "reconcile" {
                continue;
            }
            let run = slot.run_id.clone();
            let scope = scope.clone();
            section = section.item(action_row(icon, label, key).disabled(!enabled).on_select(
                move |s: &mut State| {
                    s.open_pool_form(Form::SessionChange {
                        run: run.clone(),
                        kind,
                        scope: Some(scope.clone()),
                    })
                },
            ));
        }
        let run = slot.run_id.clone();
        menu = section.item(if slot.stop_phase.is_none() {
            action_row(Icon::Stop, tr("Request stop via Dot…"), "chat-stop-session")
                .disabled(slot.replacement_in_progress)
                .on_select(move |s: &mut State| {
                    s.open_pool_form(Form::Stop {
                        run: run.clone(),
                        scope: Some(scope.clone()),
                    })
                })
        } else {
            action_row(Icon::Info, tr("View stop request…"), "chat-view-stop")
                .on_select(move |s: &mut State| open_session_panel(s, &run))
        });
    } else if let Some(slot) = start {
        let run = slot.run_id.clone();
        menu = menu.item(
            action_row(Icon::Info, tr("View launch request…"), "chat-view-launch")
                .on_select(move |s: &mut State| open_session_panel(s, &run)),
        );
    }
    if !s.is_leader_chat(chat) {
        let help = if blocked {
            tr("Release the worker or cancel its request first")
        } else {
            tr("Keep the conversation and its files")
        };
        if header || a.managed {
            menu = menu.separator_keyed("chat-history-start");
        }
        if a.managed && !a.is_main {
            let id = chat.clone();
            let archive = !a.archived;
            menu = menu.item(
                action_row(
                    Icon::Archive,
                    if archive {
                        tr("Archive chat…")
                    } else {
                        tr("Restore archived chat…")
                    },
                    "chat-archive",
                )
                .disabled(blocked)
                .help(tr(help))
                .on_select(move |s: &mut State| {
                    s.open_pool_form(Form::Archive {
                        chat: id.clone(),
                        archive,
                    })
                }),
            );
        }
        let id = chat.clone();
        menu = menu.item(
            action_row(Icon::Trash, tr("Delete chat…"), "chat-delete")
                .danger(true)
                .disabled(blocked)
                .help(tr(if blocked {
                    help
                } else {
                    tr("Delete local history only after confirmation")
                }))
                .on_select(move |s: &mut State| {
                    s.open_pool_form(Form::Delete { chat: id.clone() })
                }),
        );
    } else {
        menu = menu.separator_keyed("chat-history-start").group_label(tr("Leader chat is pinned."));
    }
    menu
}

fn open_session_panel(s: &mut State, run: &str) {
    s.pool_ui.chat_menu = false;
    s.pool_ui.row_menu = None;
    s.pool_ui.sidebar_menu = false;
    s.pool_ui.chat_list = false;
    s.pool_ui.panel = true;
    s.pool_ui.detail = Some(run.to_owned());
}

fn chat_actions(
    s: &State,
    selected: Option<&Agent>,
    narrow: bool,
    k: &Kit,
    layer: &mut Vec<El>,
) -> El {
    let trigger = Icon::More
        .button(tr("Current chat actions"))
        .key("chat-more")
        .disabled(selected.is_none())
        .on_press(|s: &mut State| {
            s.close_controls();
            s.pool_ui.pick_chat = None;
            s.pool_ui.row_menu = None;
            s.pool_ui.sidebar_menu = false;
            agent_pool::close_panel(s);
            s.pool_ui.chat_menu = !s.pool_ui.chat_menu;
        });
    let menu = Menu::new("chat-actions-menu")
        .trigger(trigger)
        .open(s.pool_ui.chat_menu && selected.is_some())
        .placement(if narrow {
            Placement::BottomEnd
        } else {
            Placement::BottomStart
        })
        .surface_fill(c(PANEL))
        .backdrop_blur(0.)
        .padding(5.)
        .max_width(274.)
        .min_width(212.)
        .label(tr("Current chat actions"))
        .on_close(|s: &mut State| s.pool_ui.chat_menu = false);
    match selected {
        Some(a) => chat_menu_entries(menu, s, a, true).build(k, layer),
        None => menu.build(k, layer),
    }
}

pub(super) fn open_row_menu(s: &mut State, id: &str, at: Option<rune::PointerPress>) {
    s.close_controls();
    agent_pool::close_panel(s);
    s.pool_ui.pick_chat = None;
    s.pool_ui.chat_menu = false;
    s.pool_ui.sidebar_menu = false;
    s.pool_ui.row_menu = Some((id.to_owned(), at));
}

pub(super) fn row_menu_overlay(s: &State, k: &Kit, layer: &mut Vec<El>) {
    let Some((id, anchor)) = &s.pool_ui.row_menu else {
        return;
    };
    let Some(a) = s.agents.iter().find(|row| row.id == *id) else {
        return;
    };
    let mut menu = Menu::new(format!("sidebar-row-actions-{id}"))
        .open(true)
        .surface_fill(c(PANEL))
        .backdrop_blur(0.)
        .padding(5.)
        .max_width(274.)
        .min_width(212.)
        .placement(Placement::RightStart)
        .label(format!("{} · {}", tr("Chat actions"), a.name))
        .group_label(&a.name)
        .modal_secondary_repost(true)
        .on_close(|s: &mut State| s.pool_ui.row_menu = None);
    if let Some(pt) = anchor {
        menu = menu.at(pt.x, pt.y);
    }
    chat_menu_entries(menu, s, a, false).build_overlay(k, layer);
}

fn sidebar_actions(s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    Menu::new("sidebar-actions")
        .trigger(
            Icon::More
                .button(tr("Chat list actions"))
                .key("sidebar-more")
                .on_press(|s: &mut State| {
                    s.pool_ui.row_menu = None;
                    s.pool_ui.sidebar_menu = !s.pool_ui.sidebar_menu;
                }),
        )
        .open(s.pool_ui.sidebar_menu)
        .placement(Placement::BottomEnd)
        .surface_fill(c(PANEL))
        .backdrop_blur(0.)
        .label(tr("Chat list actions"))
        .item(
            action_row(
                Icon::Archive,
                if s.pool_ui.show_archived {
                    tr("Back to chats")
                } else {
                    tr("Archived chats")
                },
                "open-chat-archive",
            )
            .on_select(|s: &mut State| {
                s.pool_ui.sidebar_menu = false;
                s.pool_ui.show_archived = !s.pool_ui.show_archived;
            }),
        )
        .item(action_row(Icon::Search, if s.pool_ui.sidebar_search {tr("Close chat filter")}else{tr("Find a chat by title")},"sidebar-filter-toggle")
            .on_select_tx(|s:&mut State,tx:&mut rune::Tx|{
                s.pool_ui.sidebar_menu=false;
                s.pool_ui.sidebar_search=!s.pool_ui.sidebar_search;
                if s.pool_ui.sidebar_search{tx.focus("sidebar-chat-filter",true);}
                else{s.pool_ui.sidebar_filter.replace_text("");}
            }))
        .on_close(|s: &mut State| s.pool_ui.sidebar_menu = false)
        .build(k, layer)
}

pub(super) fn latest_button(s: &State, selected: Option<&Agent>) -> Option<El> {
    selected.filter(|_| s.history_visibility.tail_gap() || s.history.bounds.has_newer).map(|_| {
        let label=tr("Jump to latest message");
        let glyph=rune::canvas(rune::Shape::new()
            .stroke(vec![[8.,2.5],[8.,13.]],1.5,c(INK))
            .stroke(vec![[3.5,8.5],[8.,13.],[12.5,8.5]],1.5,c(INK))
            .view_box(16.,16.)).size(18.,18.).a11y_hidden();
        col().key("history-jump-layer").h(36.).pin(Some(0.),None,Some(0.),Some(10.)).items_center()
            .child(col().key("history-jump-latest").size(36.,36.).radius(18.).items_center().justify_center()
            .fill(c(PANEL)).border(1.,c(EDGE)).chrome_hover(HoverSkin::Pressable)
            .chrome_button().focusable(true).press_on_return().label(label).help(label).help_above()
            .child(glyph)
            .on_press(|s:&mut State,tx:&mut rune::Tx|{
                if !s.live_history()||s.history.bounds.has_newer {
                    // Older virtual pages do not contain the tail; switch pages and land there without traversing unrelated rows.
                    s.change_history(HistoryRequest::Latest,tx);
                } else {
                    s.history_motion.discard_intent();
                    tx.scroll_to_bottom(s.history_key());
                }
            }))
    })
}

pub(super) fn composer_access(s:&State,a:&Agent,compact:bool,k:&Kit,overlays:&mut Vec<El>)->El{
    let full=a.managed&&s.managed_access_full;
    let label=tr(if full{"Full Access"}else{"Restricted"});
    let trigger=action_style::composer_surface(quiet_button(label)).key("composer-access").h(action_style::COMPOSER_SECONDARY).min_h(action_style::COMPOSER_SECONDARY).gap(4.).px(if compact{0.}else{3.}).shrink();
    let trigger=if compact{trigger.w(action_style::COMPOSER_SECONDARY).justify_center()}else{trigger};
    let trigger=trigger.shrink_by(0.);
    let trigger=trigger.child((if full{Icon::ShieldVerified}else{Icon::Shield}).composer_glyph(action_style::COMPOSER_GLYPH,if full{"#e8ae72"}else{MUTED}).key("composer-access-glyph"))
        .children((!compact).then(||composer_label(label,12.,550.,if full{"#e8ae72"}else{MUTED}).key("composer-access-label").truncate()))
        .cursor(rune::Cursor::Pointer).press_on_return().help(label).on_press(|s:&mut State|{
            s.open_controls(Tab::Access);s.attachment_menu=false;s.pool_ui.pick_chat=None;
        });
    let mut children=Vec::new();
    let trigger=Popover::new("chat-access-controls").trigger(trigger).open(s.controls.is_some_and(|t|t!=Tab::Project)).placement(Placement::TopStart).gap(7.)
        .on_close(|s:&mut State|s.close_controls()).content_with(||panel(s,Some(a),k,&mut children)).build(overlays);
    overlays.extend(children);trigger.shrink_by(0.)
}
pub(super) fn project_trigger(s: &State, a: &Agent, k: &Kit, overlays: &mut Vec<El>) -> El {
    let label=a.project_root.as_deref().map(|root|s.projects.catalog.iter().find(|p|p.root==root).map(|p|p.title.clone()).unwrap_or_else(||project_name(root).to_owned())).unwrap_or_else(||tr("Choose project").to_owned());
    let trigger = action_style::composer_surface(quiet_button(format!("Project: {label}"))).fill(c(BG))
        .key("composer-project")
        .px(13.)
        .help(
            a.project_root
                .as_deref()
                .unwrap_or(tr("Set an optional project directory")),
        )
        .child(Icon::Folder.draw(16., MUTED))
        .child(l(label, 12., 535., MUTED).truncate().min_w(0.).max_w(160.))
        .child(Icon::Down.draw(13., DIM))
        .on_press(|s: &mut State| {
            s.pool_ui.pick_chat = None;
            if s.controls.is_some() {
                s.close_controls()
            } else {
                s.open_controls(Tab::Project);
            }
        });
    let mut children=Vec::new();
    let trigger=Popover::new("chat-controls")
        .trigger(trigger)
        .open(s.controls==Some(Tab::Project))
        .placement(Placement::TopStart)
        .gap(7.)
        .label(tr("Project and access"))
        .on_close(|s: &mut State| s.close_controls())
        .content_with(||panel(s,Some(a),k,&mut children))
        .build(overlays);
    overlays.extend(children);
    trigger
}

fn panel(s: &State, selected: Option<&Agent>, k: &Kit, overlays:&mut Vec<El>) -> El {
    let current = s.controls.unwrap_or(Tab::Project);
    let mut tabs = row()
        .w_full()
        .gap(3.)
        .items_center()
        .padding(3.)
        .radius(9.)
        .fill(c(BG));
    for t in [Tab::Access, Tab::Activity, Tab::Settings].into_iter().filter(|_|s.active_draft().is_none()) {
        let active = t == current;
        tabs = tabs.child(
            row()
                .grow(1.)
                .min_w(0.)
                .h(30.)
                .gap(4.)
                .radius(6.)
                .items_center()
                .justify_center()
                .fill(if active {
                    c(SELECTED)
                } else {
                    rune::Color::TRANSPARENT
                })
                .chrome_hover(HoverSkin::Edge)
                .chrome_button()
                .focusable(true)
                .label(t.label())
                .key(match t{Tab::Project=>"controls-project",Tab::Access=>"controls-access",Tab::Activity=>"controls-activity",Tab::Settings=>"controls-settings"})
                .child(l(
                    t.label(),
                    12.,
                    if active { 600. } else { 450. },
                    if active { INK } else { MUTED },
                ))
                .disabled(selected.is_none() && t != Tab::Settings)
                .on_press(move |s: &mut State| s.open_controls(t)),
        );
    }
    let content = match current {
        Tab::Project => project(s, selected),
        Tab::Access => access(s, selected,k,overlays),
        Tab::Activity => activity(s, selected),
        Tab::Settings => settings(s),
    };
    let body = col()
        .w(420.)
        .max_h(640.)
        .min_h(0.)
        .gap(12.)
        .padding(12.)
        .children(s.active_draft().is_none().then_some(tabs))
        .child(popover::fit_scroll(col().w_full().gap(12.).child(content.key(match current {Tab::Project=>"controls-project-page",Tab::Access=>"controls-access-page",Tab::Activity=>"controls-activity-page",Tab::Settings=>"controls-settings-page"}))))
        .children((!s.error.is_empty()).then(|| {
            row()
                .w_full()
                .gap(5.)
                .items_start()
                .child(l(&s.error, 11.5, 450., "#e0ad98").grow(1.).min_w(0.))
                .child(action(tr("Dismiss")).on_press(|s: &mut State| s.error.clear()))
        }));
    popover::raised(k, body, 12.).fill(c(PANEL))
}
fn project(s:&State,selected:Option<&Agent>)->El{
    let Some(a)=selected else{return note(tr("No conversation selected."));};
    let is_new=s.is_draft_chat(&a.id);
    projects::choices(s,a,is_new&&!a.is_main&&a.managed&&!a.archived)
}

fn access(s: &State, selected: Option<&Agent>, k:&Kit, overlays:&mut Vec<El>) -> El {
    let Some(a) = selected else {
        return note(tr("No conversation selected."));
    };
    if let Some(draft)=s.active_draft(){
        let seconds=draft.timeout.or_else(||s.store.default_chat_access().ok().map(|(_,seconds)|seconds)).unwrap_or(1800);
        let full=s.managed_access_full;
        let trigger=super::settings_page::access_combo_trigger(full,"draft-access-picker","Access level")
            .on_press(|s:&mut State|{s.pool_ui.access_picker=!s.pool_ui.access_picker;s.pool_ui.timeout_picker=false;});
        let picker=Popover::new("draft-profile-picker").trigger(trigger).open(s.pool_ui.access_picker)
            .role("listbox").has_popup(Some(rune::HasPopup::Listbox)).placement(Placement::TopEnd).gap(6.).label(tr("Access level"))
            .on_close(|s:&mut State|s.pool_ui.access_picker=false)
            .content_with(||popover::raised(k,col().w(310.).padding(6.).gap(3.).children(
                [("restricted","Restricted",Icon::Shield),("full","Full Access",Icon::ShieldVerified)].map(|(profile,label,icon)|{
                    super::settings_page::access_combo_option(label,if profile=="full"{"Windows account rights. No AppContainer."}else{"Default. Commands stay in the app workspace."},icon,full==(profile=="full"))
                        .key(format!("draft-access-{profile}")).disabled(profile=="full"&&!cfg!(windows))
                        .on_press(move|s:&mut State|{if let Some(d)=s.projects.draft.as_mut(){d.profile=Some(profile.into());}s.managed_access_full=profile=="full";s.pool_ui.access_picker=false;})
                })),9.).fill(c(PANEL))).build(overlays);
        return col().w_full().gap(7.)
            .child(row().w_full().items_center().gap(8.).child(l(tr("Access level"),12.,650.,INK).grow(1.)).child(picker))
            .child(row().w_full().items_center().gap(8.).child(l(tr("Command timeout"),12.,650.,INK).grow(1.))
                .child(super::settings_page::timeout_picker(s,seconds,Some(&a.id),k,overlays)));
    }
    agent_pool::managed_access(s,a,k,overlays)
}

fn info(label: &str, value: impl Into<String>) -> El {
    row()
        .w_full()
        .gap(10.)
        .items_start()
        .child(note(label).w(125.).shrink())
        .child(l(value, 12., 450., INK).grow(1.).min_w(0.).wrap())
}
fn activity(s: &State, selected: Option<&Agent>) -> El {
    let Some(a) = selected else {
        return note(tr("No conversation selected."));
    };
    if a.managed {
        let slot = s.pool_slot_for_chat(&a.id);
        let run = slot.map(|slot| slot.run_id.clone());
        return col().gap(8.).child(heading(tr("Managed activity")))
            .child(note(slot.map(|slot|slot.status()).unwrap_or("No assigned executor")))
            .child(note(tr("Only managed MCP and proxy activity is observed. Host inference and other tools are not visible.")))
            .child(action(tr("Open agent pool")).on_press(move|s:&mut State|{s.close_controls();s.pool_ui.panel=true;s.pool_ui.detail=run.clone();}));
    }
    let id = a.id.clone();
    let next = if a.steering_mode == "inline" {
        "notification"
    } else {
        "inline"
    };
    let id2 = a.id.clone();
    let pause = !a.steering_paused;
    col()
        .w_full()
        .gap(8.)
        .child(heading(tr("Steering")))
        .child(info(
            "Inbox",
            if a.pending_inbox == 0 {
                "Clear".into()
            } else {
                format!("{} awaiting ACK", a.pending_inbox)
            },
        ))
        .child(
            row()
                .w_full()
                .items_center()
                .gap(6.)
                .child(note(tr("Delivery")))
                .child(spacer())
                .child(
                    action(if next == "notification" {
                        "Inline · Switch"
                    } else {
                        "Notification · Switch"
                    })
                    .on_press(move |s: &mut State| {
                        if let Err(e) = s.store.set_inbox_mode(&id, next) {
                            s.error = e;
                        } else {
                            s.error.clear();
                        }
                        s.refresh();
                    }),
                ),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .gap(6.)
                .child(
                    note(if pause && a.pending_inbox > 0 {
                        "Writes blocked by inbox"
                    } else if pause {
                        "Writes follow access policy"
                    } else {
                        "Writes paused by owner"
                    })
                    .grow(1.)
                    .min_w(0.),
                )
                .child(
                    action(if pause {
                        "Pause writes"
                    } else {
                        "Resume writes"
                    })
                    .help(tr(
                        "Controls future writes only; does not terminate running processes",
                    ))
                    .on_press(move |s: &mut State| {
                        if let Err(e) = s.store.set_mutations_paused(&id2, pause) {
                            s.error = e;
                        } else {
                            s.error.clear();
                        }
                        s.refresh();
                    }),
                ),
        )
        .child(separator())
        .child(heading(tr("Observed activity")))
        .child(info(tr("Status"), wait_label(a)).help(format!(
            "Local session: {}. Cloud inference state is unknown.",
            if a.online { "registered" } else { "closed" }
        )))
        .child(info("Last contact", contact_label(a)).help(format!(
            "Last authenticated tool: {}",
            a.observation.last_tool.as_deref().unwrap_or(tr("Unknown"))
        )))
        .child(info(
            "Operations",
            format!(
                "{} active · {} queued · {} RPC",
                a.observation.active_local_operations,
                a.observation.queued_local_operations,
                a.observation.active_rpcs
            ),
        ))
        .children(reported_activity(a).map(|r| info("Agent report", r)))
        .child(note(tr("Cloud inference state is unknown.")))
}
fn settings(s: &State) -> El {
    col()
        .w_full()
        .gap(10.)
        .child(
            row()
                .w_full()
                .items_center()
                .child(heading(tr("Notification sound")))
                .child(spacer())
                .child(
                    action(if s.store.desktop_sound() { "On" } else { "Off" })
                        .on_press(|s: &mut State| s.store.set_desktop_sound(!s.store.desktop_sound())),
                ),
        )
        .child(separator())
        .child(chat_identity_settings(s))
        .child(
            action(tr("Windows Hello in app settings"))
                .key("chat-open-global-device-settings")
                .on_press(|s: &mut State| s.open_settings(super::settings_page::Section::Signatures)),
        )
        .children(
            s.active
                .as_ref()
                .and_then(|id| s.agents.iter().find(|a| &a.id == id && !a.archived))
                .map(|a| {
                    action(tr("Attach files"))
                        .disabled(s.image_pick_open || s.artifacts.importing(&a.id))
                        .on_press(|s: &mut State, tx: &mut rune::Tx| {
                            s.close_controls();
                            s.pick_artifact_files(tx);
                        })
                }),
        )
}
