use super::*;
use std::fs;

#[cfg(windows)]
#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn signed_http_windows_encoding_and_raw_clixml(){
    let(s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-windows-encoding-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let file=root.join("UTF8 [file].txt");
    let source="Кириллица 🙂";
    fs::write(&file,source).unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    s.fixture_grant_managed_host(&chat,"host").unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let signed=s.send_user_composed_to(&chat,base["assignment_id"].as_str(),"signed Windows encoding fixture",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
    let reply=client.call("managed_exec_command",with(&base,json!({
        "cmd":"Get-Content -LiteralPath 'UTF8 [file].txt' -Encoding UTF8; Write-Error 'Ошибка 🙂'; exit 7",
        "owner_message_id":signed,"request_id":"encoding-clixml","wait_until":"exit","yield_time_ms":10000,
        "output_cursor":{"stdout":0,"stderr":0}}))).await;
    assert_eq!(reply["exit_code"],7,"{reply}");
    assert_eq!(reply["output_delta"]["stdout"]["data"].as_str().unwrap().trim(),source);
    let raw=reply["output_delta"]["stderr"]["data"].as_str().unwrap();
    assert!(raw.starts_with("#< CLIXML"),"{reply}");
    assert!(crate::terminal::clixml_text(raw.as_bytes()).unwrap().contains("Ошибка 🙂"));
    assert!(reply["stderr_preview"].as_str().unwrap_or("").contains("Ошибка 🙂"));
    let again=client.call("managed_get_operation",with(&base,json!({"operation_id":reply["operation_id"],
        "output_cursor":{"stdout":0,"stderr":0},"yield_time_ms":0}))).await;
    assert_eq!(again["output_delta"]["stderr"]["data"],raw);
    assert_eq!(fs::read(&file).unwrap(),source.as_bytes());
    let context=client.call("managed_get_project_context",json!({})).await;
    assert!(context["code_mode_runtime"]["state"].is_string());
    server.abort();
}

// Run in a child test process with PATH and ProgramFiles Node discovery roots
// removed. Never mutate the desktop user's environment or system installation.
#[cfg(windows)]
#[tokio::test(flavor="multi_thread",worker_threads=2)]
#[ignore="explicit child environment without Node discovery paths"]
async fn clean_no_node_preflight_standalone_still_works(){
    assert_eq!(crate::code_mode::runtime_availability()["state"],"node_not_found",
        "launch only with Node discovery paths removed from child environment");
    let(s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-no-node-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("fixture.txt"),b"standalone typed read").unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    let mid=s.send_user_composed_to(&chat,base["assignment_id"].as_str(),"Standalone read fixture",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":mid}))).await;
    let context=client.call("managed_get_project_context",json!({})).await;
    assert_eq!(context["code_mode_runtime"]["available"],false);
    assert_eq!(context["code_mode_runtime"]["state"],"node_not_found");
    let failed=client.call("managed_exec",with(&base,json!({"code":"return 1","yield_time_ms":5000}))).await;
    assert_eq!(failed["status"],"failed");
    assert!(failed["error"].as_str().unwrap_or("").contains("Node.js 22.15+"));
    let read=client.call("managed_read_file",with(&base,json!({"path":"fixture.txt"}))).await;
    assert_eq!(read["status"],"succeeded");
    assert_eq!(read["output"],"standalone typed read");
    server.abort();
}

#[cfg(windows)]
#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn signed_http_global_shell_timeout_limit_across_chats(){
    let(s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-timeout-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    s.fixture_grant_managed_host(&chat,"host").unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let signed=s.send_user_composed_to(&chat,base["assignment_id"].as_str(),"signed long-timeout fixture",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
    let context=client.call("managed_get_project_context",json!({})).await;
    assert_eq!(context["shell_execution"]["max_timeout_ms"],1800000);
    let command=|key:&str,cmd:&str|with(&base,json!({"cmd":cmd,"owner_message_id":signed,"request_id":key,"wait_until":"exit","yield_time_ms":10000}));
    let mut excessive=command("long-timeout-denied","echo synthetic-timeout");excessive["timeout_ms"]=json!(1801000);
    let denied=client.rpc("tools/call",json!({"name":"managed_exec_command","arguments":excessive}),false).await;
    assert_eq!(denied["isError"],true,"{denied}");assert!(denied.to_string().contains("owner-set limit"));
    // Test clock scale 1 ms per configured second: old 60 minutes = 3.6 s.
    // A real 5 s process proves a 120-minute choice exceeds the old 60-minute ceiling.
    s.fixture_process_timeout_scale(1);
    let cmd="Start-Sleep -Seconds 5; Write-Output 'survived-old-limit'";
    s.set_global_shell_timeout(3600).unwrap();
    let old=client.call("managed_exec_command",command("old-hour-limit",cmd)).await;
    assert_eq!(old["termination_reason"],"timeout","{old}");
    s.set_global_shell_timeout(7200).unwrap();
    let extended=client.call("managed_exec_command",command("new-two-hours",cmd)).await;
    assert_eq!(extended["exit_code"],0,"{extended}");
    assert!(extended["process_elapsed_seconds"].as_f64().unwrap()>3.6);
    assert!(extended["output_delta"]["stdout"]["data"].as_str().unwrap().contains("survived-old-limit"));
    // Unlimited omission actually removes the local timer; even a test-scale
    // zero lifetime would immediately kill this command in the old implementation.
    s.set_global_shell_timeout(0).unwrap();
    let ctx=client.call("managed_get_project_context",json!({})).await;
    assert!(ctx["shell_execution"]["max_timeout_ms"].is_null());assert_eq!(ctx["shell_execution"]["timeout_unlimited"],true);
    let unlimited=client.call("managed_exec_command",command("unlimited-short-real","Start-Sleep -Seconds 1; Write-Output 'no local deadline'")).await;
    assert_eq!(unlimited["exit_code"],0,"{unlimited}");
    let mut explicit=command("explicit-under-unlimited","echo finite");explicit["timeout_ms"]=json!(14400000);
    let explicit=client.call("managed_exec_command",explicit).await;assert_eq!(explicit["exit_code"],0,"{explicit}");
    let mut running=command("unlimited-cancellable","Start-Sleep -Seconds 20");running["yield_time_ms"]=json!(0);
    let mut running=client.call("managed_exec_command",running).await;
    let id=running["operation_id"].clone();
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(8);
    while running["execution_phase"]!="running"{assert!(std::time::Instant::now()<deadline);running=client.call("managed_get_operation",json!({"operation_id":id,"yield_time_ms":0})).await;}
    client.call("managed_cancel_operation",json!({"operation_id":id})).await;
    loop{let result=client.call("managed_get_operation",json!({"operation_id":id,"yield_time_ms":1000})).await;if result["finished"]==true{assert_eq!(result["status"],"cancelled","{result}");break;}assert!(std::time::Instant::now()<deadline);}
    s.fixture_process_timeout_scale(0);
    s.set_global_shell_timeout(600).unwrap();
    let ctx=client.call("managed_get_project_context",json!({})).await;assert_eq!(ctx["shell_execution"]["max_timeout_ms"],600000);
    let other=s.create_pool_chat("Second global timeout fixture",false).unwrap();
    s.set_project_root(&other,Some(&root)).unwrap();s.fixture_grant_managed_host(&other,"host").unwrap();
    // Two genuinely independent MCP sessions and existing chat assignments.
    let mut second_client=Client::connect_strict(client.url.clone()).await;
    let connected=second_client.call("managed_connect",json!({"model":"gpt-6.3-astra","wait_ms":0})).await;
    let second=s.assign_pool_runtime(connected["run_id"].as_str().unwrap(),&other).unwrap().id;
    let task=s.send_user_composed_to(&other,Some(&second),"Signed second chat",&[],None).unwrap();
    second_client.call("managed_read_inbox",json!({})).await;second_client.accept_fixture(json!({"message_id":task})).await;
    let ctx=second_client.call("managed_get_project_context",json!({})).await;assert_eq!(ctx["shell_execution"]["max_timeout_ms"],600000);
    let over=second_client.rpc("tools/call",json!({"name":"managed_exec_command","arguments":{"cmd":"echo denied","owner_message_id":task,"timeout_ms":601000}}),false).await;
    assert_eq!(over["isError"],true,"{over}");assert!(over.to_string().contains("owner-set limit"));
    s.set_global_shell_timeout(0).unwrap();
    for ctx in [client.call("managed_get_project_context",json!({})).await,second_client.call("managed_get_project_context",json!({})).await]{
        assert!(ctx["shell_execution"]["max_timeout_ms"].is_null());assert_eq!(ctx["shell_execution"]["timeout_unlimited"],true);
    }
    let second_result=second_client.call("managed_exec_command",json!({"cmd":"Write-Output 'second chat'","owner_message_id":task,"wait_until":"exit"})).await;
    assert_eq!(second_result["exit_code"],0,"{second_result}");
    second_client.close().await;
    server.abort();
}

#[cfg(all(windows,feature="desktop"))]
#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn new_chat_defaults_apply_to_native_and_managed_creation(){
    let(s,mut client,_base,old,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let home=target.join(format!("new-chat-defaults-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&home).unwrap();
    let root=crate::managed_path::prepare_default_workspace(&home).unwrap();
    s.install_default_pool_workspace(&root).unwrap();
    s.set_global_shell_timeout(600).unwrap();
    s.set_default_chat_profile("full").unwrap();s.set_global_shell_timeout(0).unwrap();
    let native=s.create_pool_chat("Native default fixture",false).unwrap();
    let managed=client.call("managed_admin_action",json!({"action":"create_chat","parameters":{
        "request_id":uuid::Uuid::new_v4().to_string(),"title":"Managed default fixture"}})).await;
    let managed=managed["chat_id"].as_str().unwrap();
    for id in [&native[..],managed]{
        let access=s.local_managed_host_access(id).unwrap();
        assert!(access.owner_full);assert_eq!(access.max_shell_timeout_seconds,0);
        assert_eq!(access.root.as_deref(),root.to_str());
    }
    let old_access=s.local_managed_host_access(&old).unwrap();
    assert!(!old_access.owner_full);assert_eq!(old_access.max_shell_timeout_seconds,0);
    s.set_default_chat_profile("restricted").unwrap();s.set_global_shell_timeout(1800).unwrap();
    let later=s.create_pool_chat("After default change",false).unwrap();
    let access=s.local_managed_host_access(&later).unwrap();assert!(!access.owner_full);assert_eq!(access.max_shell_timeout_seconds,1800);
    assert!(s.local_managed_host_access(&native).unwrap().owner_full);assert_eq!(s.local_managed_host_access(managed).unwrap().max_shell_timeout_seconds,1800);
    server.abort();
}
