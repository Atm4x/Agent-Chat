use super::{ACCENT, BG, EDGE, INK, MUTED, PANEL, SURFACE, State, c, history_button, l, tr};
use crate::{compiler_diagnostics as diag, task_plan::{Status,TaskState}};
use rune::{El, ScrollSpec, TextStyle, col, row, spacer};

pub(super) fn plan(s: &State) -> Option<El> {
    let plan = &s.task_plan;
    if plan.steps.is_empty() {
        return None;
    }
    let done = plan
        .steps
        .iter()
        .filter(|step| step.status == Status::Completed)
        .count();
    let mut surface = col()
        .key("chat-task-plan")
        .w_full()
        .min_w(0.)
        .px(8.)
        .py(3.)
        .gap(2.)
        .radius(7.)
        .fill(c(PANEL));
    let head = row()
        .w_full()
        .min_w(0.)
        .items_center()
        .gap(8.)
        .h(28.)
        .child(l(tr("Task plan"), 12., 600., INK).shrink())
        .child(l(format!("{done}/{}", plan.steps.len()), 11., 500., ACCENT).shrink());
    let mut head = head;
    if let Some(label)=match plan.task_state {
        Some(TaskState::NewerInstruction)=>Some("Newer instruction"),
        Some(TaskState::Finished)=>Some("Task finished"),
        Some(TaskState::AssignmentEnded)=>Some("Assignment ended"),
        _=>None,
    } {
        head=head.child(l(tr(label),10.5,500.,MUTED).truncate().min_w(0.).key("task-plan-state"));
    }
    if !s.plan_open && !matches!(plan.task_state,Some(TaskState::Finished|TaskState::AssignmentEnded|TaskState::NewerInstruction))
        && let Some(active) = plan
            .steps
            .iter()
            .find(|step| step.status == Status::InProgress)
    {
        head = head.child(
            l(&active.step, 11., 450., MUTED)
                .truncate()
                .grow(1.)
                .min_w(0.),
        );
    } else {
        head = head.child(spacer().grow(1.));
    }
    surface = surface.child(
        head.child(
            history_button(tr(if s.plan_open {
                "Hide plan"
            } else {
                "Show plan"
            }))
            .key("task-plan-toggle")
            .on_press(|s: &mut State| {
                s.plan_open = !s.plan_open;
            }),
        ),
    );
    if s.plan_open {
        let body = col()
            .w_full()
            .min_w(0.)
            .gap(4.)
            .padding(5.)
            .children(
                plan.explanation
                    .as_ref()
                    .map(|text| l(text, 11., 400., MUTED).wrap()),
            )
            .children(plan.steps.iter().enumerate().map(|(i, step)| {
                let (status, color) = match step.status {
                    Status::Completed => (tr("Completed"), "#a7c996"),
                    Status::InProgress => (tr("In progress"), ACCENT),
                    Status::Pending => (tr("Pending"), MUTED),
                };
                row()
                    .w_full()
                    .min_w(0.)
                    .key(format!("task-plan-step-{i}"))
                    .gap(7.)
                    .items_start()
                    .child(l(format!("{}.", i + 1), 11., 500., MUTED).shrink())
                    .child(l(&step.step, 12., 450., INK).wrap().grow(1.).min_w(0.))
                    .child(l(status, 10.5, 500., color).shrink())
            }));
        surface = surface.child(
            col()
                .w_full()
                .max_h(172.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(body),
        );
    }
    Some(
        col()
            .w_full()
            .px(14.)
            .py(3.)
            .items_center()
            .child(surface.max_w(super::CONTENT_WIDTH)),
    )
}

pub(super) fn show_diagnostic(
    s: &mut State,
    root: &str,
    workdir: Option<&str>,
    d: &diag::Diagnostic,
) {
    let root = std::path::Path::new(root);
    let cwd = crate::managed_path::target_dir(root, workdir.unwrap_or("."));
    match cwd.and_then(|cwd| diag::preview(root, &cwd, d)) {
        Ok(preview) => {
            s.diagnostic_preview = Some(preview);
            s.error.clear();
        }
        Err(e) => {
            s.error = e;
        }
    }
}

pub(super) fn source(s: &State) -> Option<El> {
    let source = s.diagnostic_preview.as_ref()?;
    let heading = format!("{}:{}:{}", source.name, source.line, source.column);
    let rows = col()
        .w_full()
        .min_w(0.)
        .children(source.text.iter().map(|(n, text)| {
            let active = *n == source.line;
            let mut line = row()
                .w_full()
                .min_w(0.)
                .gap(7.)
                .px(6.)
                .py(2.)
                .items_start()
                .key(format!("diagnostic-source-line-{n}"))
                .child(
                    l(
                        n.to_string(),
                        11.,
                        500.,
                        if active { ACCENT } else { MUTED },
                    )
                    .w(41.)
                    .shrink(),
                )
                .child(
                    rune::text(text)
                        .font(TextStyle::new(12., 450.).mono())
                        .color(c(INK))
                        .wrap()
                        .selectable(true)
                        .grow(1.)
                        .min_w(0.),
                );
            if active {
                line = line.fill(c("#253140"));
            }
            line
        }));
    Some(
        col().w_full().px(14.).py(3.).items_center().child(
            col()
                .key("diagnostic-source")
                .w_full()
                .min_w(0.)
                .max_w(super::CONTENT_WIDTH)
                .padding(7.)
                .gap(4.)
                .radius(7.)
                .fill(c(SURFACE))
                .border(1., c(EDGE))
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .min_w(0.)
                        .gap(6.)
                        .child(l(heading, 12., 650., INK).truncate().grow(1.).min_w(0.))
                        .child(
                            history_button(tr("Close source"))
                                .key("diagnostic-source-close")
                                .on_press(|s: &mut State| s.diagnostic_preview = None),
                        ),
                )
                .child(
                    col()
                        .w_full()
                        .max_h(176.)
                        .fill(c(BG))
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(rows),
                ),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        local_tool::{Call, Operation},
        store::Store,
    };
    use std::{
        fs,
        path::Path,
        time::{Duration, Instant},
    };
    fn settle(rt: &mut rune::Runtime<State>) {
        for _ in 0..18 {
            rt.frame(0.016);
        }
    }
    fn click(rt: &mut rune::Runtime<State>, key: &str) {
        let e = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("Missing Rune control {key}"));
        let [x, y, w, h] = e.rect;
        rt.pointer_down(x + w / 2., y + h / 2.);
        rt.pointer_up(x + w / 2., y + h / 2.);
        settle(rt);
    }
    fn capture(rt: &mut rune::Runtime<State>, name:&str, width:u32, height:u32) {
        let flag=if name=="rune-plan-diagnostics-fixture.png"{"AGENT_CHAT_FIXTURE_RENDER"}else{"AGENT_CHAT_COMPACT_FIXTURE_RENDER"};
        if std::env::var(flag).ok().as_deref() != Some("1") {
            return;
        }
        use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
        let Some(gpu) = Gpu::test_headless() else {
            return;
        };
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let target = Offscreen::new(&gpu.device, width, height);
        let root = std::path::PathBuf::from("target").join("developer-tools-evidence");
        fs::create_dir_all(&root).unwrap();
        let file = root.join(name);
        rt.update(|_, tx| {
            tx.capture_frame(move |_: &mut State, result, _| {
                let p = result.unwrap();
                image::save_buffer(&file, &p.rgba, p.width, p.height, image::ColorType::Rgba8)
                    .unwrap();
            })
        });
        rt.frame(0.016);
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, rt);
        rt.frame(0.016);
    }

    async fn workspace_ui_fixture(durable:bool) -> (
        Store,
        std::path::PathBuf,
        std::path::PathBuf,
        String,
        crate::mcp::TestMcpClient,
        serde_json::Value,
        tokio::task::JoinHandle<std::io::Result<()>>,
    ) {
        let target = crate::project_context::canonical_directory(
            &std::env::current_dir().unwrap().join("target"),
        )
        .unwrap();
        let scratch = target.join(format!("agent-chat-workspace-ui-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&scratch).unwrap();
        let root = crate::managed_path::prepare_default_workspace(&scratch).unwrap();
        let db_path=scratch.join("chat-profile-test.sqlite3");
        let store=Store::open_with_desktop(if durable{&db_path}else{Path::new(":memory:")},true).unwrap();
        store.install_default_pool_workspace(&root).unwrap();
        store.set_desktop_language("en").unwrap();
        let chat = store
            .create_pool_chat("Synthetic workspace task", true)
            .unwrap();
        let (mut client,server)=fixture_http_client(&store).await;
        let worker=fixture_http_worker(&store,&mut client).await;
        let (auth,_)=fixture_http_task(&store,&mut client,&chat,&worker,"Inspect the available test workspace.").await;
        (store, scratch, root, chat, client, auth, server)
    }
    fn extras(base: &serde_json::Value, v: serde_json::Value) -> serde_json::Value {
        let mut out = base.clone();
        out.as_object_mut()
            .unwrap()
            .extend(v.as_object().unwrap().clone());
        out
    }
    fn clear_workspace(scratch: &Path, root: &Path) {
        fs::remove_dir(root).unwrap();
        fs::remove_dir(root.parent().unwrap()).unwrap();
        fs::remove_dir(scratch).unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 3)]
    async fn native_workspace_mcp_lists_empty_populated_missing_and_steered() {
        use serde_json::json;
        let (s, scratch, root, chat, mut client, auth, server) = workspace_ui_fixture(false).await;
        let context = client
            .call("managed_get_project_context", auth.clone())
            .await;
        assert_eq!(context["project_selected"], false);
        assert_eq!(context["workspace_source"], "default_workspace");
        assert_eq!(context["workspace_display"], "~/.chatagent/workspace");
        let empty = client
            .call("managed_list_dir", extras(&auth, json!({"path":"."})))
            .await;
        assert_eq!(empty["directory_listing"], "no_visible_entries");
        assert_eq!(empty["directory_entries"],json!([]));
        fs::write(root.join("visible.txt"), "fixture data").unwrap();
        let list = client
            .call("managed_list_dir", extras(&auth, json!({"path":"."})))
            .await;
        assert_eq!(list["directory_listing"], "entries");
        assert_eq!(list["directory_entries"],json!(["visible.txt"]));
        fs::write(root.join("z-second.txt"), "fixture data").unwrap();
        let first=client.call("managed_list_dir",extras(&auth,json!({"path":".","limit":1}))).await;
        assert_eq!(first["directory_entries"],json!(["visible.txt"]));
        assert_eq!(first["next_offset"],2);
        let second=client.call("managed_list_dir",extras(&auth,json!({"path":".","offset":first["next_offset"]}))).await;
        assert_eq!(second["directory_entries"],json!(["z-second.txt"]));
        assert!(second["next_offset"].is_null());
        fs::remove_file(root.join("z-second.txt")).unwrap();
        let missing = client
            .call(
                "managed_list_dir",
                extras(&auth, json!({"path":"fixture-missing-folder"})),
            )
            .await;
        assert_eq!(missing["error"]["code"], "directory_not_found");
        assert_eq!(missing["stdout"], "");

        // A genuine nested ListDir is reserved and waits at the fixture gate
        // before any filesystem effect. The app receives a new owner instruction
        // at that point, not a fabricated interrupted result or a slow FS guess.
        let gate = s.fixture_gate_next_proxy();
        let aid = auth["assignment_id"].as_str().unwrap();
        let cell = client
            .call(
                "managed_exec",
                extras(
                    &auth,
                    json!({
            "code":"return await tools.list_dir({path:'.'});","yield_time_ms":20}),
                ),
            )
            .await;
        tokio::time::timeout(Duration::from_secs(4), async {
            while !gate.entered() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let newer = s
            .send_user_composed_to(&chat, Some(aid), "Switch to another task.", &[], None)
            .unwrap();
        let wait = client
            .call(
                "managed_wait",
                extras(
                    &auth,
                    json!({"cell_id":cell["cell_id"],"yield_time_ms":2000}),
                ),
            )
            .await;
        assert_eq!(wait["steering"]["pending_message_id"], newer);
        gate.release();
        client.call("managed_read_inbox", auth.clone()).await;
        client
            .call(
                "managed_ack_message",
                extras(&auth, json!({"message_id":newer})),
            )
            .await;
        let cell_id = cell["operation_id"].as_i64().unwrap();
        let child = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(row) = s
                    .history(&chat)
                    .unwrap()
                    .iter()
                    .filter(|m| m.role == "tool")
                    .find(|m| {
                        let c: Call = serde_json::from_str(&m.text).unwrap();
                        c.trace
                            .as_ref()
                            .is_some_and(|t| t.parent_message_id == cell_id)
                            && !c.in_flight()
                    })
                {
                    break row.clone();
                }
                tokio::time::sleep(Duration::from_millis(12)).await;
            }
        })
        .await
        .unwrap();
        let raw: Call = serde_json::from_str(&child.text).unwrap();
        assert_eq!(raw.failure_code(), Some("steering_required"));
        assert!(raw.stdout.is_empty());

        let mut state = State::new(s.clone(), "synthetic MCP".into());
        state.virtual_history = false;
        state.focused = false;
        let gid = empty["operation_id"].as_i64().unwrap();
        let mut rt = rune::Runtime::new(
            state,
            super::super::view,
            (1120., 930.),
            rune::Env::new(true, 1.),
        );
        let clip = rune::clipboard::memory();
        rt.use_clipboard(&clip);
        settle(&mut rt);
        click(&mut rt, &format!("tool-group-header-{gid}"));
        let text = |rt: &rune::Runtime<State>, mid: i64| {
            rt.elements()
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(&format!("tool-outcome-{mid}")))
                .and_then(|e| e.text.clone())
        };
        let list_id = list["operation_id"].as_i64().unwrap();
        let missing_id=missing["operation_id"].as_i64().unwrap();
        for mid in [gid,list_id,missing_id,child.id] {
            assert!(text(&rt,mid).is_none(),"collapsed card exposed a second line");
        }
        click(&mut rt,&format!("tool-line-{gid}"));
        assert_eq!(text(&rt,gid).as_deref(),Some("No visible entries in this folder"));
        click(&mut rt,&format!("tool-line-{gid}"));
        click(&mut rt,&format!("tool-line-{list_id}"));
        assert_eq!(text(&rt,list_id).as_deref(),Some("visible.txt"));
        click(&mut rt,&format!("tool-copy-{list_id}"));
        assert_eq!(clip.text().as_ref().map(|t|t.as_str()),Some("visible.txt"));
        assert!(rt.find(&format!("tool-command-{list_id}")).is_none());
        click(&mut rt,&format!("tool-line-{list_id}"));
        click(&mut rt,&format!("tool-line-{missing_id}"));
        assert_eq!(text(&rt,missing_id).as_deref(),Some("Folder not found in this workspace"));
        click(&mut rt,&format!("tool-line-{missing_id}"));
        click(&mut rt,&format!("tool-line-{}",child.id));
        assert_eq!(text(&rt,child.id).as_deref(),Some("Not started: a new instruction arrived"));
        click(&mut rt,&format!("tool-line-{}",child.id));
        click(&mut rt,&format!("tool-line-{gid}"));
        rt.set_viewport((650.,840.),1.);
        rt.update(|st,_|st.set_ui_language(super::super::UiLanguage::Russian));
        settle(&mut rt);
        assert_eq!(text(&rt,gid).as_deref(),Some("В папке нет доступных записей"));
        assert!(rt.elements().iter().filter(|e|!e.exiting&&e.key.as_deref().is_some_and(|k|k.starts_with("tool-outcome-")))
            .all(|e|e.rect[0]>=0. && e.rect[0]+e.rect[2]<=650.));
        capture(&mut rt,"rune-tool-results-ru-narrow.png",650,840);
        let got = s
            .local_copy_tool_result(&chat, missing["operation_id"].as_i64().unwrap())
            .unwrap();
        assert!(got.contains("WORKSPACE_DIRECTORY_NOT_FOUND"));
        fs::remove_file(root.join("visible.txt")).unwrap();
        clear_workspace(&scratch, &root);
        server.abort();
    }

    async fn fixture_http_client(s:&Store)->(crate::mcp::TestMcpClient,tokio::task::JoinHandle<std::io::Result<()>>) {
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}/mcp",listener.local_addr().unwrap());
        let server=tokio::spawn(crate::mcp::serve(s.clone(),listener));
        (crate::mcp::TestMcpClient::connect(url).await,server)
    }
    async fn fixture_http_worker(s:&Store,client:&mut crate::mcp::TestMcpClient)->serde_json::Value {
        use serde_json::json;
        let run=uuid::Uuid::new_v4().to_string();
        s.queue_pool_launch(&run,None,None,"gpt-6.2-sol","worker",20).unwrap();
        let invite=s.pool_handoff(&run).unwrap();
        let reply=client.call("managed_connect",
            json!({"run_id":run,"invitation":invite["invitation"],"accept_role":"worker"})).await;
        assert!(reply["assignment"].is_null());
        json!({"run_id":run,"runtime_token":reply["runtime_token"]})
    }
    async fn fixture_http_task(s:&Store,client:&mut crate::mcp::TestMcpClient,chat:&str,worker:&serde_json::Value,text:&str)
        ->(serde_json::Value,i64) {
        use serde_json::json;
        let run=worker["run_id"].as_str().unwrap();
        let mid=s.send_user_to_recipient(chat,Some(crate::store::OutboundRecipient::AvailableWorker(run)),text,&[],None).unwrap();
        let state=client.call("managed_status",worker.clone()).await;
        let auth=extras(worker,json!({"assignment_id":state["assignment"]["id"]}));
        let got=client.call("managed_read_inbox",auth.clone()).await;
        assert_eq!(got["messages"][0]["id"],mid);
        assert_eq!(client.call("managed_ack_message",extras(&auth,json!({"message_id":mid}))).await["acknowledged"],true);
        (auth,mid)
    }
    async fn fixture_http_followup(s:&Store,client:&mut crate::mcp::TestMcpClient,chat:&str,auth:&serde_json::Value,text:&str)->i64 {
        use serde_json::json;
        let mid=s.send_user_composed_to(chat,auth["assignment_id"].as_str(),text,&[],None).unwrap();
        client.call("managed_read_inbox",auth.clone()).await;
        assert_eq!(client.call("managed_ack_message",extras(auth,json!({"message_id":mid}))).await["acknowledged"],true);
        mid
    }
    async fn fixture_finish(s:&mut crate::mcp::TestMcpClient,auth:&serde_json::Value,mid:i64) {
        let out=s.call("managed_send_message",extras(auth,serde_json::json!({"request_id":uuid::Uuid::new_v4().to_string(),"kind":"final","text":"Fixture completed.","reply_to_message_id":mid}))).await;
        assert_eq!(out["assignment_released"],true,"{out}");
    }
    fn fixture_access_runtime(s:&Store,chat:&str)->rune::Runtime<State> {
        let mut state=State::new(s.clone(),"synthetic MCP".into());
        state.virtual_history=false;
        state.focused=false;
        let mut rt=rune::Runtime::new(state,super::super::view,(1120.,930.),rune::Env::new(true,1.));
        rt.update(|st,_|st.select(chat.into()));
        settle(&mut rt);
        click(&mut rt,"composer-project");
        click(&mut rt,"controls-access");
        rt
    }


    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn existing_owner_host_profile_projectless_absolute_effect_needs_current_signature() {
        use serde_json::json;
        let (s,scratch,root,chat,mut client,auth,server)=workspace_ui_fixture(false).await;
        let path=scratch.join("outside-cwd.txt");
        fs::write(&path,"before").unwrap();
        let path_text=path.to_str().unwrap().trim_start_matches(r"\\?\");
        let command=format!("[IO.File]::WriteAllText('{}','updated')",path_text.replace(char::from(39),"''"));
        let unsigned=fixture_http_followup(&s,&mut client,&chat,&auth,"Unsigned fixture command.").await;
        let rpc=|mid|json!({"name":"managed_exec_command","arguments":extras(&auth,json!({
            "cmd":command,"owner_message_id":mid,"yield_time_ms":5000
        }))});
        assert_eq!(client.rpc("tools/call",rpc(unsigned),false).await["isError"],true);
        let mut ui=fixture_access_runtime(&s,&chat);
        click(&mut ui,"managed-access-picker");
        click(&mut ui,"managed-host-enable-owner-full");
        assert_eq!(s.local_managed_host_access(&chat).unwrap().state,"enabled","{:?}",ui.state.error);
        assert!(s.local_managed_host_access(&chat).unwrap().owner_full);
        assert_eq!(client.rpc("tools/call",rpc(unsigned),false).await["isError"],true);
        assert_eq!(fs::read_to_string(&path).unwrap(),"before");
        s.authorize_synthetic_owner_for_acceptance();
        let signed=fixture_http_followup(&s,&mut client,&chat,&auth,"Signed isolated absolute-path fixture command.").await;
        let context=client.call("managed_get_project_context",auth.clone()).await;
        assert_eq!(context["project_selected"],false);
        assert!(s.local_managed_workspace_root(&chat).unwrap().is_none());
        let result=client.call("managed_exec_command",rpc(signed)["arguments"].clone()).await;
        assert_eq!(result["exit_code"],0,"{result}");
        assert_eq!(fs::read_to_string(&path).unwrap(),"updated");
        click(&mut ui,"managed-access-picker");
        click(&mut ui,"managed-host-enable-restricted");
        assert_eq!(s.local_managed_host_access(&chat).unwrap().state,"isolation_pending");
        assert_eq!(client.rpc("tools/call",rpc(signed),false).await["isError"],true);
        drop(ui);client.close().await;server.abort();
        fs::remove_file(path).unwrap();
        clear_workspace(&scratch,&root);
    }

    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "requires isolated registered AppContainer MCP fixture"]
    async fn registered_appcontainer_projectless_managed_exec_command() {
        use serde_json::json;
        let fixture=std::path::PathBuf::from(std::env::var_os("AGENT_CHAT_APPCONTAINER_FIXTURE_DIR").unwrap());
        let fixture=crate::project_context::canonical_directory(&fixture).unwrap();
        let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
        assert_eq!(fixture.parent(),Some(target.as_path()));
        assert_eq!(fixture.file_name(),Some(std::ffi::OsStr::new("appcontainer-process-probe")));
        let automatic=std::env::var_os("AGENT_CHAT_APPCONTAINER_OWNER_PROVISION").is_some();
        let profile_dir=if automatic{fixture.join(format!("mcp-auto-{}",uuid::Uuid::new_v4().simple()))}else{fixture.join("mcp-profile")};
        if automatic{fs::create_dir(&profile_dir).unwrap();}
        let root=crate::managed_path::prepare_default_workspace(&profile_dir).unwrap();
        let allowed=root.join("allowed-mcp.txt");
        let denied=if automatic{profile_dir.join("denied-mcp.txt")}else{fixture.join("denied-mcp.txt")};
        if automatic{fs::write(&denied,"before").unwrap();}
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        s.install_default_pool_workspace(&root).unwrap();
        let chat=s.create_pool_chat("Isolated managed AppContainer",true).unwrap();
        struct DefaultIsolationCleanup(Store,std::path::PathBuf);
        impl Drop for DefaultIsolationCleanup {
            fn drop(&mut self){self.0.fixture_remove_default_windows_isolation(&self.1);}
        }
        let cleanup=automatic.then(||DefaultIsolationCleanup(s.clone(),root.clone()));
        if !automatic{
            s.fixture_grant_managed_host(&chat,"host").unwrap();
            let profile=s.local_managed_host_access(&chat).unwrap().profile_id.unwrap();
            s.bind_provisioned_appcontainer(&chat,&profile,
                &std::env::var("AGENT_CHAT_APPCONTAINER_FIXTURE_SID").unwrap(),&root).unwrap();
        }
        assert_eq!(fs::read_to_string(&denied).unwrap(),"before");
        s.authorize_synthetic_owner_for_acceptance();
        let (mut client,server)=fixture_http_client(&s).await;
        let worker=fixture_http_worker(&s,&mut client).await;
        let (auth,mid)=fixture_http_task(&s,&mut client,&chat,&worker,"Run the bounded MCP fixture.").await;
        let ctx=client.call("managed_get_project_context",auth.clone()).await;
        assert_eq!(ctx["project_selected"],false);
        assert_eq!(ctx["workspace_source"],"default_workspace");
        assert!(s.local_managed_workspace_root(&chat).unwrap().is_none());
        let cmd="[IO.File]::WriteAllText('allowed-mcp.txt','bounded')";
        if automatic{
            assert_eq!(ctx["managed_shell_mode"],"restricted");
            assert_eq!(ctx["managed_shell_profile"],"isolation_pending");
            let existing=root.join("existing.txt");
            fs::write(&existing,"preserve").unwrap();
            let refused=client.rpc("tools/call",json!({"name":"managed_exec_command","arguments":extras(&auth,json!({"cmd":cmd,"owner_message_id":mid}))}),false).await;
            assert_eq!(refused["isError"],true,"{refused}");
            assert!(refused.to_string().contains("already contains files"),"{refused}");
            assert!(!allowed.exists());
            fs::remove_file(existing).unwrap();
        }
        let ok=client.call("managed_exec_command",extras(&auth,json!({"cmd":cmd,"owner_message_id":mid,"yield_time_ms":5000}))).await;
        assert_eq!(ok["exit_code"],0,"{ok}");
        assert_eq!(fs::read_to_string(&allowed).unwrap().trim(),"bounded");
        assert_eq!(client.call("managed_get_project_context",auth.clone()).await["managed_shell_profile"],"enabled");
        let path=denied.to_str().unwrap().trim_start_matches(r"\\?\");
        let cmd=format!("[IO.File]::WriteAllText('{}','outside')",path.replace(char::from(39),"''"));
        let refused=client.call("managed_exec_command",extras(&auth,json!({"cmd":cmd,"owner_message_id":mid,"yield_time_ms":5000}))).await;
        assert!(refused["exit_code"].as_i64().is_some_and(|code|code!=0),"{refused}");
        assert_eq!(fs::read_to_string(&denied).unwrap(),"before");
        if automatic {
            let profile=s.local_managed_host_access(&chat).unwrap().profile_id.unwrap();
            s.revoke_managed_host_profile(&chat,&profile).unwrap();
            assert!(!s.local_managed_host_access(&chat).unwrap().restricted);
            let mut ui=fixture_access_runtime(&s,&chat);
            click(&mut ui,"managed-access-picker");
            click(&mut ui,"managed-host-enable-owner-full");
            let view=s.local_managed_host_access(&chat).unwrap();
            assert!(view.owner_full&&view.state=="enabled","owner full selection failed: {:?}",ui.state.error);
            let old=client.rpc("tools/call",json!({"name":"managed_exec_command","arguments":extras(&auth,json!({"cmd":cmd,"owner_message_id":mid}))}),false).await;
            assert_eq!(old["isError"],true,"a profile transition must not reuse a prior grant");
            let next=fixture_http_followup(&s,&mut client,&chat,&auth,"Signed exact outer fixture comparison.").await;
            let full=client.call("managed_exec_command",extras(&auth,json!({"cmd":cmd,"owner_message_id":next,"yield_time_ms":5000}))).await;
            assert_eq!(full["exit_code"],0,"{full}");
            assert_eq!(fs::read_to_string(&denied).unwrap(),"outside");
            click(&mut ui,"managed-access-picker");
            click(&mut ui,"managed-host-enable-restricted");
            assert_eq!(s.local_managed_host_access(&chat).unwrap().state,"isolation_pending");
            let stale=client.rpc("tools/call",json!({"name":"managed_exec_command","arguments":extras(&auth,json!({"cmd":cmd,"owner_message_id":next}))}),false).await;
            assert_eq!(stale["isError"],true,"{stale}");
            let current=fixture_http_followup(&s,&mut client,&chat,&auth,"Use restricted workspace again.").await;
            let bounded=client.call("managed_exec_command",extras(&auth,json!({"cmd":"[IO.File]::WriteAllText('allowed-mcp.txt','bounded-again')","owner_message_id":current,"yield_time_ms":5000}))).await;
            assert_eq!(bounded["exit_code"],0,"{bounded}");
            assert_eq!(fs::read_to_string(&allowed).unwrap(),"bounded-again");
            assert_eq!(fs::read_to_string(&denied).unwrap(),"outside");
        }
        drop(cleanup);
        client.close().await;server.abort();
    }

    #[tokio::test(flavor="multi_thread",worker_threads=3)]
    async fn native_workspace_persistent_chat_profile_cold_mcp_reassignment_and_revocation() {
        use serde_json::json;
        let (s,scratch,root,chat,mut client,auth,server)=workspace_ui_fixture(true).await;
        let db_path=scratch.join("chat-profile-test.sqlite3");
        let unprepared=root.join("existing-work.txt");
        fs::write(&unprepared,"Synthetic existing file").unwrap();
        s.authorize_synthetic_owner_for_acceptance();
        let mid=fixture_http_followup(&s,&mut client,&chat,&auth,"Run the first harmless local fixture command.").await;
        let command=if cfg!(windows){r#"Write-Output 'host-output'; [Console]::Error.WriteLine('host-error'); exit 7"#}
            else{"printf 'host-output\\n'; printf 'host-error\\n' >&2; exit 7"};
        let args=extras(&auth,json!({"cmd":command,"owner_message_id":mid}));
        let invoke=|arguments:serde_json::Value| json!({"name":"managed_exec_command","arguments":arguments});
        for tty in [false,true] {
            let off=client.rpc("tools/call",invoke(extras(&args,json!({"tty":tty}))),false).await;
            assert!(off["isError"]==true&&(off.to_string().contains("isolation")||off.to_string().contains("use pipes")),"{off}");
        }
        let mut rt=fixture_access_runtime(&s,&chat);
        assert_eq!(s.local_managed_host_access(&chat).unwrap().state,"isolation_pending");
        #[cfg(windows)]
        s.enable_owner_full_default_commands(&chat,root.to_str().unwrap(),None).unwrap();
        #[cfg(not(windows))]
        s.fixture_grant_managed_host(&chat,"host").unwrap();
        let mid=fixture_http_followup(&s,&mut client,&chat,&auth,"Run under the explicitly selected profile.").await;
        let args=extras(&auth,json!({"cmd":command,"owner_message_id":mid}));
        rt.update(|st,_|{st.refresh();});
        settle(&mut rt);
        let profile=s.local_managed_host_access(&chat).unwrap();
        assert_eq!(profile.state,"enabled");
        let profile_id=profile.profile_id.unwrap();
        assert!(!rt.elements().iter().any(|e|e.key.as_deref()==Some("managed-host-confirm")&&!e.exiting));
        capture(&mut rt,"rune-managed-chat-profile-enabled.png",1120,930);

        let ctx=client.call("managed_get_project_context",auth.clone()).await;
        assert_eq!(ctx["managed_shell"],true);
        assert_eq!(ctx["project_selected"],false);
        assert_eq!(ctx["workspace_source"],"default_workspace");
        assert!(s.local_managed_workspace_root(&chat).unwrap().is_none());
        assert_eq!(ctx["managed_shell_grant_scope"],"current_chat");
        assert_eq!(ctx["managed_read_only_shell"],false);
        let receipt=client.call("managed_verify_owner_message",extras(&auth,json!({"message_id":mid}))).await;
        assert_eq!(receipt["current_owner_message"],true);
        assert!(receipt["receipt"].is_object());
        let out=client.call("managed_exec_command",args).await;
        assert_eq!(out["exit_code"],7,"{out}");
        assert_eq!(out["output_mode"],"separate_pipes");
        let copy:serde_json::Value=serde_json::from_str(&s.local_copy_tool_result(&chat,out["operation_id"].as_i64().unwrap()).unwrap()).unwrap();
        assert_eq!(copy["source"],"capture");
        assert_eq!(copy["stdout"]["data"].as_str().unwrap().trim_end(),"host-output");
        assert_eq!(copy["stderr"]["data"].as_str().unwrap().trim_end(),"host-error");
        let operation=out["operation_id"].as_i64().unwrap();
        let std=s.owner_tool_output_page(&chat,operation,"stdout",0).unwrap().unwrap();
        let err=s.owner_tool_output_page(&chat,operation,"stderr",0).unwrap().unwrap();
        assert_eq!(std.text.trim_end(),"host-output");
        assert_eq!(err.text.trim_end(),"host-error");
        assert!(!std.more&&!err.more);
        assert!(s.owner_tool_output_page("different-chat",operation,"stdout",0).is_err());
        let noisy=if cfg!(windows) { r#"[Console]::Write(('x' * 17000) + 'PAGE_END')"# }
            else { r#"printf '%017000dPAGE_END' 0"# };
        let long=client.call("managed_exec_command",extras(&auth,json!({"cmd":noisy,"owner_message_id":mid}))).await;
        assert_eq!(long["exit_code"],0,"{long}");
        let long=long["operation_id"].as_i64().unwrap();
        let first=s.owner_tool_output_page(&chat,long,"stdout",0).unwrap().unwrap();
        let second=s.owner_tool_output_page(&chat,long,"stdout",first.next).unwrap().unwrap();
        let last=s.owner_tool_output_page(&chat,long,"stdout",second.next).unwrap().unwrap();
        assert_eq!((first.text.len(),second.text.len()),(8192,8192));
        assert!(first.more&&second.more&&!last.more&&last.text.ends_with("PAGE_END"));
        let exact=s.local_copy_tool_result(&chat,long).unwrap();
        assert_eq!(exact,[first.text,second.text,last.text].concat());
        fixture_finish(&mut client,&auth,mid).await;
        assert_eq!(s.local_managed_host_access(&chat).unwrap().profile_id.as_deref(),Some(profile_id.as_str()));

        // The same owned runtime in a different chat does not carry the
        // profile, even though its working folder and signer are identical.
        let other=s.create_pool_chat("Other synthetic chat",false).unwrap();
        let first=serde_json::json!({"run_id":auth["run_id"],"runtime_token":auth["runtime_token"]});
        let (other_auth,other_mid)=fixture_http_task(&s,&mut client,&other,&first,"Inspect another chat.").await;
        assert_eq!(client.call("managed_get_project_context",other_auth.clone()).await["managed_shell"],false);
        for tty in [false,true] {
            let denied=client.rpc("tools/call",invoke(extras(&other_auth,json!({"cmd":command,"owner_message_id":other_mid,"tty":tty}))),false).await;
            assert!(denied["isError"]==true&&(denied.to_string().contains("isolation")||denied.to_string().contains("use pipes")),"{denied}");
        }
        assert!(s.revoke_managed_host_profile(&other,&profile_id).is_err());
        fixture_finish(&mut client,&other_auth,other_mid).await;

        // A different Worker receives a second signed task in the first
        // chat. No second button click or synthetic Hello renewal.
        let new_worker=fixture_http_worker(&s,&mut client).await;
        let (second,second_mid)=fixture_http_task(&s,&mut client,&chat,&new_worker,"Run a separate signed command.").await;
        assert_ne!(auth["run_id"],second["run_id"]);assert_ne!(auth["assignment_id"],second["assignment_id"]);
        assert_eq!(s.local_managed_host_access(&chat).unwrap().profile_id.as_deref(),Some(profile_id.as_str()));
        let stale=client.rpc("tools/call",invoke(extras(&second,json!({"cmd":command,"owner_message_id":mid}))),false).await;
        assert_eq!(stale["isError"],true,"the saved profile is not a replay permission");
        let receipt=client.call("managed_verify_owner_message",extras(&second,json!({"message_id":second_mid}))).await;
        assert_eq!(receipt["current_owner_message"],true);
        let out=client.call("managed_exec_command",extras(&second,json!({"cmd":command,"owner_message_id":second_mid,"tty":cfg!(windows)}))).await;
        assert_eq!(out["exit_code"],7,"{out}");
        assert_eq!(out["output_mode"],if cfg!(windows){"terminal_combined"}else{"separate_pipes"});
        assert!(crate::local_tool::vt_preview(out["output"].as_str().unwrap_or("")).contains("host-output"));

        // Revocation also fences new effects in an existing terminal. Poll
        // is observation only, and the owner can still stop the exact Job.
        #[cfg(windows)]
        let running={
            fs::write(root.join("hold.py"),"import time\nprint('HOLD',flush=True)\ntime.sleep(25)\n").unwrap();
            let live=client.call("managed_exec_command",extras(&second,json!({"cmd":"python -u hold.py","owner_message_id":second_mid,"tty":true,"yield_time_ms":25}))).await;
            let sid=live["session_id"].as_i64().unwrap_or_else(||panic!("{live}"));
            let limit=tokio::time::Instant::now()+Duration::from_secs(8);
            loop {
                let v=client.call("managed_write_stdin",extras(&second,json!({"session_id":sid,"chars":"","yield_time_ms":100}))).await;
                if v["output"].as_str().unwrap_or("").contains("HOLD"){break;}
                assert!(v["finished"]!=true&&tokio::time::Instant::now()<limit,"{v}");
            }
            sid
        };
        #[cfg(windows)]
        let queued={
            let v=client.call("managed_exec_command",extras(&second,json!({"cmd":command,"owner_message_id":second_mid,"yield_time_ms":0}))).await;
            assert_eq!(v["status"],"queued","{v}");
            v["operation_id"].as_i64().unwrap()
        };
        rt.update(|st,_|{st.refresh();});
        settle(&mut rt);
        click(&mut rt,"managed-access-picker");
        let hit=rt.elements().iter().find(|e|!e.exiting&&e.key.as_deref()==Some("managed-host-enable-restricted")).unwrap().rect;
        click(&mut rt,"managed-host-enable-restricted");
        assert_eq!(s.local_managed_host_access(&chat).unwrap().state,"isolation_pending",
            "Rune revoke did not settle: rect={hit:?}, error={:?}, active_exact={}, overlay_open={}",
            rt.state.error,rt.state.active.as_deref()==Some(chat.as_str()),rt.state.controls.is_some());
        assert_eq!(client.call("managed_get_project_context",second.clone()).await["managed_shell"],false);
        #[cfg(windows)] {
            let removed=client.call("managed_write_stdin",extras(&second,json!({"session_id":queued,"chars":"","yield_time_ms":0}))).await;
            assert_eq!(removed["status"],"expired","{removed}");
            assert!(removed["error"]["message"].as_str().unwrap_or("").contains("profile changed"));
            for (name,v) in [
                ("managed_write_stdin",json!({"session_id":running,"chars":"fixture-not-sent\r","yield_time_ms":10})),
                ("managed_resize_terminal",json!({"session_id":running,"cols":110,"rows":35}))
            ] {
                let blocked=client.rpc("tools/call",json!({"name":name,"arguments":extras(&second,v)}),false).await;
                assert!(blocked["isError"]==true,"{blocked}");
            }
            s.cancel_local_tool_owner(running).unwrap();
            let done=client.call("managed_write_stdin",extras(&second,json!({"session_id":running,"chars":"","yield_time_ms":4000}))).await;
            assert_eq!(done["status"],"cancelled","{done}");
            fs::remove_file(root.join("hold.py")).unwrap();
        }
        for tty in [false,true] {
            let denied=client.rpc("tools/call",invoke(extras(&second,json!({"cmd":command,"owner_message_id":second_mid,"tty":tty}))),false).await;
            assert_eq!(denied["isError"],true);
        }
        #[cfg(windows)]
        s.enable_owner_full_default_commands(&chat,root.to_str().unwrap(),None).unwrap();
        #[cfg(not(windows))]
        s.fixture_grant_managed_host(&chat,"host").unwrap();
        rt.update(|st,_|{st.refresh();});
        settle(&mut rt);
        let profile_id=s.local_managed_host_access(&chat).unwrap().profile_id.unwrap();
        let revoked_owner_epoch=client.rpc("tools/call",invoke(extras(&second,json!({"cmd":command,"owner_message_id":second_mid}))),false).await;
        assert_eq!(revoked_owner_epoch["isError"],true,"re-enabling cannot revive a revoked instruction");
        fixture_finish(&mut client,&second,second_mid).await;
        drop(rt);
        s.drain_app_shutdown().await;
        s.finish_exit().unwrap();
        client.close().await;
        server.abort();let _=server.await;drop(s);

        // A cold Store open on the same isolated database keeps the explicit
        // chat profile but neither a live Worker route nor the device lease.
        let s=Store::open_with_desktop(&db_path,true).unwrap();
        s.install_default_pool_workspace(&root).unwrap();
        let profile=s.local_managed_host_access(&chat).unwrap();
        assert_eq!(profile.state,"enabled");
        assert_eq!(profile.profile_id.as_deref(),Some(profile_id.as_str()));
        assert_eq!(s.local_managed_host_access(&other).unwrap().state,"isolation_pending");
        assert_eq!(s.local_message_signing_remaining(&chat),0);
        let (mut client,server)=fixture_http_client(&s).await;
        let rejected=client.rpc("tools/call",json!({"name":"managed_status","arguments":new_worker}),false).await;
        assert_eq!(rejected["isError"],true);
        let worker=fixture_http_worker(&s,&mut client).await;
        let (cold,unsigned)=fixture_http_task(&s,&mut client,&chat,&worker,"This new cold message is unsigned.").await;
        assert_eq!(client.call("managed_get_project_context",cold.clone()).await["managed_shell"],true);
        let no_lease=client.rpc("tools/call",invoke(extras(&cold,json!({"cmd":command,"owner_message_id":unsigned}))),false).await;
        assert_eq!(no_lease["isError"],true,"persistent profile must not persist identity proof");
        s.authorize_synthetic_owner_for_acceptance();
        let signed=fixture_http_followup(&s,&mut client,&chat,&cold,"Now run the cold-start fixture command.").await;
        let out=client.call("managed_exec_command",extras(&cold,json!({"cmd":command,"owner_message_id":signed}))).await;
        assert_eq!(out["exit_code"],7);
        let mut rt=fixture_access_runtime(&s,&chat);
        click(&mut rt,"managed-access-picker");
        click(&mut rt,"managed-host-enable-restricted");
        drop(rt);
        s.drain_app_shutdown().await;
        s.finish_exit().unwrap();
        client.close().await;
        server.abort();let _=server.await;drop(s);
        let s=Store::open_with_desktop(&db_path,true).unwrap();
        s.install_default_pool_workspace(&root).unwrap();
        assert_eq!(s.local_managed_host_access(&chat).unwrap().state,"isolation_pending");
        drop(s);
        for name in ["chat-profile-test.sqlite3","chat-profile-test.sqlite3-wal","chat-profile-test.sqlite3-shm"]{
            let file=scratch.join(name);let deadline=tokio::time::Instant::now()+Duration::from_secs(3);
            loop {match fs::remove_file(&file){
                Ok(())=>break,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>break,
                Err(e) if e.raw_os_error()==Some(32)&&tokio::time::Instant::now()<deadline=>{
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                Err(e)=>panic!("isolated test database handle did not close: {e}"),
            }}
        }
        fs::remove_file(unprepared).unwrap();
        clear_workspace(&scratch,&root);
    }

    #[test]
    fn native_rune_plan_file_navigation_and_cancel_controls() {
        let base = crate::project_context::canonical_directory(
            &std::env::current_dir().unwrap().join("target"),
        )
        .unwrap();
        let root = base.join(format!("agent-chat-rune-devtools-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        fs::write(
            root.join("fixture.rs"),
            "fn main() {\n    let answer = missing_value;\n}\n",
        )
        .unwrap();
        let s = Store::open_with_desktop(Path::new(":memory:"), true).unwrap();
        let chat = s.create_pool_chat("Developer tools fixture", true).unwrap();
        s.set_project_root(&chat, Some(&root)).unwrap();
        let run = uuid::Uuid::new_v4().to_string();
        s.queue_pool_launch(&run, Some(&chat), None, "gpt-6.2-sol", "worker", 20)
            .unwrap();
        let h = s.pool_handoff(&run).unwrap();
        let invite = h["invitation"].as_str().unwrap();
        s.ack_pool_launch(&run, invite, true).unwrap();
        let worker = s.connect_pool_runtime_fixture(&run, invite).unwrap();
        let aid = worker.assignment.as_ref().unwrap().id.as_str();
        let token = &worker.runtime_token;
        s.fixture_grant_managed_host(&chat, "host").unwrap();
        s.authorize_synthetic_owner_for_acceptance();
        let task = s
            .send_user_composed_to(
                &chat,
                Some(aid),
                "Review the source fixture and verify it.",
                &[],
                None,
            )
            .unwrap();
        s.managed_inbox(&run, token, aid).unwrap();
        s.ack_managed_message(&run, token, aid, task).unwrap();
        s.update_managed_plan(
            &run,
            token,
            aid,
            "plan",
            0,
            Some("Bounded native test".into()),
            vec![
                crate::task_plan::Step {
                    step: "Inspect fixture".into(),
                    status: Status::Completed,
                },
                crate::task_plan::Step {
                    step: "Verify diagnostic".into(),
                    status: Status::InProgress,
                },
            ],
        )
        .unwrap();
        let scope = s.code_scope(&run, token, aid).unwrap();
        let cell = s
            .begin_code_observation(&run, token, aid, "test-cell", 80, &scope)
            .unwrap();
        // Native viewport test uses real stored shell output. The exact Cargo
        // JSON parser is additionally exercised against real Cargo via HTTP.
        let line = r#"{"reason":"compiler-message","message":{"message":"cannot find missing_value","level":"error","code":{"code":"E0425"},"spans":[{"file_name":"fixture.rs","line_start":2,"column_start":18,"is_primary":true}]}}"#;
        let script = if cfg!(windows) {
            format!("Write-Output '{line}'\nexit 101")
        } else {
            format!("printf '%s\\n' '{line}'\nexit 101")
        };
        let op = Operation::Coding {
            tool: crate::coding::Tool::ExecCommand {
                cmd: script,
                workdir: None,
                shell: None,
                login: false,
                interactive: false,
                terminal_size: None,
                timeout_seconds: 10,
            },
        };
        let (build, _) = s
            .request_pool_project_operation(&run, token, aid, "compiler", op, Some(task))
            .unwrap();
        let start = Instant::now();
        loop {
            let call = s.pool_read_result(&run, token, aid, build).unwrap();
            if !call.in_flight() {
                assert_eq!(call.diagnostics[0].line, Some(2));
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(12));
        }
        let mut state = State::new(s.clone(), "http://127.0.0.1:0/mcp".into());
        state.virtual_history = false;
        let mut rt = rune::Runtime::new(
            state,
            super::super::view,
            (1150., 940.),
            rune::Env::new(true, 1.),
        );
        settle(&mut rt);
        click(&mut rt, "task-plan-toggle");
        assert!(rt.state.plan_open);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("task-plan-step-1"))
        );
        click(&mut rt, &format!("tool-group-header-{cell}"));
        click(&mut rt, &format!("tool-line-{cell}"));
        click(&mut rt, &format!("tool-cancel-{cell}"));
        let receipt: Call = serde_json::from_str(
            &s.history(&chat)
                .unwrap()
                .iter()
                .find(|m| m.id == cell)
                .unwrap()
                .text,
        )
        .unwrap();
        assert!(receipt.cancel_requested);
        s.publish_code_observation(
            cell,
            "test-cell",
            String::new(),
            87,
            Some(("terminated", None)),
        )
        .unwrap();
        rt.update(|s, _| {
            s.refresh();
        });
        settle(&mut rt);
        click(&mut rt, &format!("tool-line-{cell}"));
        click(&mut rt, &format!("tool-line-{build}"));
        click(&mut rt, &format!("tool-diagnostic-{build}-0"));
        let preview = rt.state.diagnostic_preview.as_ref().unwrap();
        assert_eq!(
            (preview.name.as_str(), preview.line, preview.column),
            ("fixture.rs", 2, 18)
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("diagnostic-source-line-2"))
        );
        capture(&mut rt,"rune-plan-diagnostics-fixture.png",1150,940);
        click(&mut rt, "diagnostic-source-close");
        assert!(rt.state.diagnostic_preview.is_none());
        let steering=s.send_user_composed_to(&chat,Some(aid),"Fixture next instruction.",&[],None).unwrap();
        assert!(steering>task);
        rt.update(|s,_|{s.refresh();});
        settle(&mut rt);
        assert!(rt.elements().iter().any(|e|e.key.as_deref()==Some("task-plan-state")));
        assert_eq!(rt.state.task_plan.task_state,Some(TaskState::NewerInstruction));
        fs::remove_file(root.join("fixture.rs")).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
