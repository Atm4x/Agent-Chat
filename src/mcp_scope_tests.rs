use super::*;

#[cfg(all(windows,feature="desktop"))]
#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn managed_scope_http_distinguishes_typed_root_and_actual_shell_profile(){
    let (s,mut client,base,chat,server)=coding_fixture().await;
    let dir=std::env::current_dir().unwrap().join("target").join(format!("scope-fixture-{}",uuid::Uuid::new_v4()));
    let a=dir.join("A");
    let b=dir.join("B");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(b.join("OutsideRepo/.git")).unwrap();
    fs::write(a.join("visible.txt"),"A visible fixture").unwrap();
    fs::write(b.join("outside.txt"),"B scope sentinel").unwrap();
    struct FixtureCleanup(std::path::PathBuf);
    impl Drop for FixtureCleanup{fn drop(&mut self){
        let _=fs::remove_file(self.0.join("A/visible.txt"));
        let _=fs::remove_file(self.0.join("B/outside.txt"));
        let _=fs::remove_dir(self.0.join("B/OutsideRepo/.git"));
        let _=fs::remove_dir(self.0.join("B/OutsideRepo"));
        let _=fs::remove_dir(self.0.join("A"));
        let _=fs::remove_dir(self.0.join("B"));
        let _=fs::remove_dir(&self.0);
    }}
    let _fixture=FixtureCleanup(dir);
    let a=crate::project_context::canonical_directory(&a).unwrap();
    let b=crate::project_context::canonical_directory(&b).unwrap();
    let junction=a.join("linked-b");
    let quote=|p:&std::path::Path| format!("'{}'",p.to_str().unwrap().replace('\'',"''"));
    let make_link=format!("New-Item -ItemType Junction -Path {} -Target {} -ErrorAction Stop | Out-Null",quote(&junction),quote(&b));
    let link=std::process::Command::new("powershell.exe").args(["-NoProfile","-NonInteractive","-Command",&make_link]).output().unwrap();
    let junction_created=link.status.success();
    if !junction_created {eprintln!("T3 junction check NOT VERIFIED: Windows fixture creation refused, exit={:?}",link.status.code());}
    struct LinkCleanup(std::path::PathBuf);
    impl Drop for LinkCleanup{fn drop(&mut self){let _=fs::remove_dir(&self.0);}}
    let _guard=LinkCleanup(junction);
    s.set_project_root(&chat,Some(&a)).unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let mid=s.send_user_composed_to(&chat,base["assignment_id"].as_str(),"Synthetic scope fixture",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":mid}))).await;
    let search=||with(&base,json!({"name":"OutsideRepo"}));
    let context=client.call("managed_get_project_context",json!({})).await;
    assert_eq!(context["approved_roots"][0]["display"],"A");
    assert_eq!(context["shell_execution"]["mode"],"restricted");
    assert_eq!(context["shell_execution"]["profile_ready"],false);
    let missing=client.call("managed_find_repository",search()).await;
    assert_eq!(missing["complete"],true,"{missing}");
    assert_eq!(missing["matches"],json!([]));
    assert_eq!(missing["search_scope"]["workspace_display"],"A");
    assert_eq!(missing["searched_roots"],json!(["."]));
    let outside=||format!("Get-Content -LiteralPath {} -Encoding UTF8",quote(&b.join("outside.txt")));
    let shell=|id:&str,owner:i64|with(&base,json!({"cmd":outside(),"owner_message_id":owner,
        "request_id":id,"yield_time_ms":5000,"wait_until":"exit","output_cursor":{"stdout":0,"stderr":0}}));
    let denied=client.rpc("tools/call",json!({"name":"managed_exec_command","arguments":shell("restricted",mid)}),false).await;
    assert_eq!(denied["isError"],true,"selected project cannot implicitly launch Restricted shell");
    s.enable_owner_full_project_commands(&chat,a.to_str().unwrap(),None).unwrap();
    let context=client.call("managed_get_project_context",json!({})).await;
    assert_eq!(context["shell_execution"]["mode"],"full");
    assert_eq!(context["shell_execution"]["process_isolation"],"host_permissions_not_sandboxed_by_agent_chat");
    assert_eq!(context["approved_roots"][0]["display"],"A");
    let full_search=client.call("managed_find_repository",search()).await;
    assert_eq!(full_search["matches"],json!([]));
    assert_eq!(full_search["search_scope"]["workspace_display"],"A");
    let paths=if junction_created{vec!["../B/outside.txt","linked-b/outside.txt"]}else{vec!["../B/outside.txt"]};
    for path in paths {
        let response=client.rpc("tools/call",json!({"name":"managed_read_file","arguments":with(&base,json!({"path":path}))}),false).await;
        assert!(!response.to_string().contains("B scope sentinel"));
        assert!(response["isError"]==true||response["structuredContent"]["status"]=="failed","{response}");
    }
    let signed=s.send_user_composed_to(&chat,base["assignment_id"].as_str(),"Read the synthetic outside file with approved Full shell",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
    let read=client.call("managed_exec_command",shell("full",signed)).await;
    assert_eq!(read["exit_code"],0);
    assert_eq!(read["output_delta"]["stdout"]["data"].as_str().unwrap().trim(),"B scope sentinel");
    // New read after project replacement is bound to the new root, never stale A.
    s.set_project_root(&chat,Some(&b)).unwrap();
    let new_context=client.call("managed_get_project_context",json!({})).await;
    assert_eq!(new_context["approved_roots"][0]["display"],"B");
    let missing=client.rpc("tools/call",json!({"name":"managed_read_file","arguments":with(&base,json!({"path":"visible.txt"}))}),false).await;
    assert!(missing["isError"]==true||missing["structuredContent"]["status"]=="failed","{missing}");
    assert!(!missing.to_string().contains("A visible fixture"));
    server.abort();
}

#[cfg(all(windows,feature="desktop"))]
#[tokio::test(flavor="multi_thread",worker_threads=3)]
#[ignore="requires OS permission to provision a synthetic Windows AppContainer"]
async fn managed_scope_http_restricted_default_workspace_is_actually_isolated(){
    let (s,mut client,base,chat,server)=coding_fixture().await;
    let home=std::env::current_dir().unwrap().join("target").join(format!("scope-restricted-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&home).unwrap();
    let home=crate::project_context::canonical_directory(&home).unwrap();
    let a=crate::managed_path::prepare_default_workspace(&home).unwrap();
    let b=home.join(".chatagent/B");
    fs::create_dir_all(b.join("OutsideRepo/.git")).unwrap();
    fs::write(b.join("outside.txt"),"B scope sentinel").unwrap();
    struct FixtureCleanup(crate::store::Store,std::path::PathBuf,std::path::PathBuf);
    impl Drop for FixtureCleanup{fn drop(&mut self){
        let home=&self.1;
        self.0.fixture_remove_default_windows_isolation(&self.2);
        let _=fs::remove_file(self.2.join("inside.txt"));
        let _=fs::remove_file(home.join(".chatagent/B/outside.txt"));
        let _=fs::remove_dir(home.join(".chatagent/B/OutsideRepo/.git"));
        let _=fs::remove_dir(home.join(".chatagent/B/OutsideRepo"));
        let _=fs::remove_dir(home.join(".chatagent/B"));
        let _=fs::remove_dir(&self.2);
        let _=fs::remove_dir(home.join(".chatagent"));
        let _=fs::remove_dir(home);
    }}
    let _fixture=FixtureCleanup(s.clone(),home,a.clone());
    s.install_default_pool_workspace(&a).unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let mid=s.send_user_composed_to(&chat,base["assignment_id"].as_str(),"Synthetic isolated workspace inspection",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":mid}))).await;
    let context=client.call("managed_get_project_context",json!({})).await;
    assert_eq!(context["shell_execution"]["mode"],"restricted");
    assert_eq!(context["shell_execution"]["process_isolation"],"appcontainer_not_yet_provisioned");
    let search=client.call("managed_find_repository",with(&base,json!({"name":"OutsideRepo"}))).await;
    assert_eq!(search["matches"],json!([]));
    assert_eq!(search["search_scope"]["workspace_display"],"~/.chatagent/workspace");
    assert_eq!(search["complete"],true);
    let shell=|id:&str,cmd:&str|with(&base,json!({"cmd":cmd,"owner_message_id":mid,
        "request_id":id,"yield_time_ms":10000,"wait_until":"exit","output_cursor":{"stdout":0,"stderr":0}}));
    let response=client.rpc("tools/call",json!({"name":"managed_exec_command",
        "arguments":shell("inside","[IO.File]::WriteAllText('inside.txt','allowed')")}),false).await;
    assert_ne!(response["isError"],true,"Synthetic restricted command refused: {}",response["structuredContent"]["error"]);
    let ok=response["structuredContent"].clone();
    assert_eq!(ok["exit_code"],0,"{ok}");
    assert_eq!(fs::read_to_string(a.join("inside.txt")).unwrap(),"allowed");
    let context=client.call("managed_get_project_context",json!({})).await;
    assert_eq!(context["shell_execution"]["process_isolation"],"configured_appcontainer");
    let outside=format!("Get-Content -LiteralPath '{}' -Encoding UTF8 -ErrorAction Stop",
        b.join("outside.txt").to_str().unwrap().replace('\'',"''"));
    let denied=client.call("managed_exec_command",shell("outside",&outside)).await;
    assert!(denied["exit_code"].as_i64().is_some_and(|c|c!=0),"{denied}");
    assert!(!denied.to_string().contains("B scope sentinel"));
    server.abort();
}
