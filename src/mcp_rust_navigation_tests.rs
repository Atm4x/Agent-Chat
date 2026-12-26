use super::*;

#[cfg(all(windows,feature="desktop"))]
#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn lsp_http_rust_analyzer_full_profile_semantic_batch(){
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    let chat=s.create_pool_chat("Synthetic Rust navigation",false).unwrap();
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url=format!("http://{}/mcp",listener.local_addr().unwrap());
    let server=tokio::spawn(super::super::super::super::serve(s.clone(),listener));
    let mut client=Client::connect_strict(url.clone()).await;
    let conn=client.call("managed_connect",json!({"model":"gpt-6.2-sol","wait_ms":0})).await;
    let assignment=s.assign_pool_runtime(conn["run_id"].as_str().unwrap(),&chat).unwrap().id;
    let base=json!({});
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("rust-nav-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("Cargo.toml"),"[package]\nname=\"rust_nav_fixture\"\nversion=\"0.1.0\"\nedition=\"2021\"\n\n[workspace]\n").unwrap();
    fs::write(root.join("Cargo.lock"),"version = 3\n\n[[package]]\nname = \"rust_nav_fixture\"\nversion = \"0.1.0\"\n").unwrap();
    let source="pub fn widget() -> u32 { 42 }\npub fn test() -> u32 { let _ = \"\u{1f600}\"; widget() }\npub trait Worker { fn perform(&self); }\npub struct Job; impl Worker for Job { fn perform(&self) {} }\npub struct A { pub value: u32 }\npub struct B { pub value: u32 }\npub fn take_a(a:A) ->u32 { a.value }\npub fn take_b(b:B) ->u32 { b.value }\npub fn broken() { let x = ; }\n";
    fs::write(root.join("src/lib.rs"),source).unwrap();
    let mut expanded=source.to_owned();
    expanded.push_str("mod refs_a;\nmod refs_b;\npub fn paging_marker()->u32 { 0 }\n");
    fs::write(root.join("src/lib.rs"),&expanded).unwrap();
    let generate_refs=|name:&str,count:usize|(0..count).map(|i|format!("pub fn {name}_{i}()->u32 {{ super::paging_marker() }}\n")).collect::<String>();
    fs::write(root.join("src/refs_a.rs"),generate_refs("a",90)).unwrap();
    fs::write(root.join("src/refs_b.rs"),generate_refs("b",75)).unwrap();
    let col=|line:usize,needle:&str|{
        let text=source.lines().nth(line).unwrap();
        text[..text.find(needle).unwrap()].encode_utf16().count()
    };
    let widget_col=col(1,"widget");
    assert_ne!(widget_col,source.lines().nth(1).unwrap().find("widget").unwrap());
    let a_value_col=col(6,"value");
    s.set_project_root(&chat,Some(&root)).unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let task=s.send_user_composed_to(&chat,Some(&assignment),"signed semantic navigation fixture",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    client.accept_fixture(with(&base,json!({"message_id":task}))).await;
    let restricted=client.rpc("tools/call",json!({"name":"managed_lsp","arguments":with(&base,json!({"server":"rust-analyzer","owner_message_id":task,
        "queries":[{"kind":"definition","path":"src/lib.rs","line":1,"column_utf16":widget_col}]}))}),false).await;
    assert_eq!(restricted["isError"],true,"restricted must not launch analyzer");
    let before=client.call("managed_get_project_context",json!({})).await;
    assert_eq!(before["lsp"],crate::coding::lsp::capabilities());
    s.enable_owner_full_project_commands(&chat,root.to_str().unwrap(),None).unwrap();
    let task=s.send_user_composed_to(&chat,Some(&assignment),"signed Full semantic navigation fixture",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(json!({"message_id":task})).await;
    let preflight=client.call("managed_get_project_context",base.clone()).await;
    assert_eq!(preflight["lsp"],before["lsp"]);
    assert_eq!(preflight["lsp"]["initialization"],"lazy_on_request");
    let args=with(&base,json!({"server":"rust-analyzer","owner_message_id":task,"request_id":"rust-nav-fixture-batch","timeout_ms":120000,"yield_time_ms":1000,
        "queries":[{"kind":"definition","path":"src/lib.rs","line":1,"column_utf16":widget_col},
            {"kind":"references","path":"src/lib.rs","line":6,"column_utf16":a_value_col},
            {"kind":"hover","path":"src/lib.rs","line":1,"column_utf16":widget_col},
            {"kind":"workspace_symbols","query":"widget"},
            {"kind":"diagnostics","path":"src/lib.rs"},
            {"kind":"implementation","path":"src/lib.rs","line":2,"column_utf16":13},
            {"kind":"incoming_calls","path":"src/lib.rs","line":0,"column_utf16":7},
            {"kind":"outgoing_calls","path":"src/lib.rs","line":1,"column_utf16":7}]}));
    let mut result=client.call("managed_lsp",args.clone()).await;
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(130);
    while result["finished"]!=true{assert!(std::time::Instant::now()<deadline,"navigation fixture exceeded deadline");result=client.call("managed_get_operation",with(&base,json!({"operation_id":result["operation_id"],"yield_time_ms":1000}))).await;}
    eprintln!("rust navigation fixture result: {}",result["lsp"]);
    assert_eq!(result["status"],"succeeded","{result}");
    let out=&result["lsp"];
    assert_eq!(out["index_ready"],true);
    assert_eq!(out["results"][0]["items"][0]["path"],"src/lib.rs","{out}");
    assert_eq!(out["results"][0]["items"][0]["range"]["start"]["line"],0);
    let lines=out["results"][1]["items"].as_array().unwrap().iter().map(|v|v["range"]["start"]["line"].as_u64().unwrap()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(lines,std::collections::BTreeSet::from([4,6]),"same-named A.value and B.value must not mix: {out}");
    assert!(!out["results"][2]["items"].as_array().unwrap().is_empty(),"{out}");
    assert!(!out["results"][3]["items"].as_array().unwrap().is_empty(),"{out}");
    let diagnostics=&out["results"][4];
    assert!(matches!(diagnostics["status"].as_str(),Some("ok"|"partial")),"{diagnostics}");
    assert_eq!(diagnostics["diagnostics_scope"],"analyzer_native_only");
    assert_eq!(diagnostics["compiler_check"],false);
    assert_eq!(diagnostics["complete"],false);
    if diagnostics["status"]=="ok"{
        assert!(diagnostics["items"].as_array().unwrap().iter().any(|v|v["range"]["start"]["line"]==8 && v["message"].as_str().is_some_and(|m|m.contains("Syntax Error")||m.contains("expected"))),"{diagnostics}");
    }else{
        assert!(diagnostics["items"].as_array().unwrap().is_empty());
        assert_eq!(diagnostics["reason"],"No analyzer-native items; compiler checks not run");
        eprintln!("Actual native syntax diagnostics unavailable in bounded pull; explicit partial retained");
    }
    assert!(!out["results"][5]["items"].as_array().unwrap().is_empty(),"{out}");
    assert!(!out["results"][6]["items"].as_array().unwrap().is_empty(),"{out}");
    assert!(!out["results"][7]["items"].as_array().unwrap().is_empty(),"{out}");
    assert!(!out.to_string().contains(root.to_str().unwrap()));
    let replay=client.call("managed_lsp",args).await;
    assert_eq!(replay["operation_id"],result["operation_id"]);
    let outside=client.rpc("tools/call",json!({"name":"managed_lsp","arguments":with(&base,json!({"server":"rust-analyzer","owner_message_id":task,
        "queries":[{"kind":"definition","path":"../outside.rs","line":0,"column_utf16":0}]}))}),false).await;
    assert_eq!(outside["isError"],true);
    assert_eq!(out["cold_start"],true);
    assert_eq!(out["autoreload_disabled_confirmed"],true);
    assert_eq!(out["graph_fingerprint_verified"],true);
    assert_eq!(out["cache_retained"],true);
    let initial=out["analyzer_instance"].clone();
    assert_eq!(out["document_versions"]["src/lib.rs"],1);
    // Real semantic references across two modules: >64 and >100, not mocked fixture rows.
    let marker=json!({"kind":"references","path":"src/lib.rs","line":11,"column_utf16":7});
    let mut page_query=marker.clone();
    let mut seen=std::collections::BTreeSet::new();let mut first_cursor=None;
    for page in 0..8{
        let r=wait_nav(&mut client,json!({"server":"rust-analyzer","owner_message_id":task,
            "request_id":format!("refs-page-{page}"),"queries":[page_query.clone()]})).await;
        let r=&r["lsp"]["results"][0];
        assert_eq!(r["status"],"ok","{r}");assert_eq!(r["matched_visible"],166,"{r}");
        let locations=r["items"].as_array().unwrap();assert!(!locations.is_empty()&&locations.len()<=64);
        assert!(serde_json::to_vec(locations).unwrap().len()<=8192);
        for x in locations{assert!(seen.insert((x["path"].as_str().unwrap().to_owned(),x["range"]["start"]["line"].as_u64().unwrap())),"duplicate reference across pages");}
        if page==0{assert_eq!(r["complete"],false);first_cursor=r["next_cursor"].as_str().map(str::to_owned);}
        if let Some(cursor)=r["next_cursor"].as_str(){page_query["cursor"]=json!(cursor);}
        else{assert_eq!(r["page_complete"],true);assert_eq!(r["remaining_visible"],0);break;}
    }
    assert_eq!(seen.len(),166);
    let initial_cursor=first_cursor.expect("reference result must page");
    assert_eq!(seen.iter().filter(|(p,_)|p=="src/refs_a.rs").count(),90);
    assert_eq!(seen.iter().filter(|(p,_)|p=="src/refs_b.rs").count(),75);
    let mut filtered=marker.clone();filtered["path_prefix"]=json!("src/refs_a.rs");filtered["limit"]=json!(5);
    // Get a limited first page through the same actual nested MCP route.
    let args=json!({"server":"rust-analyzer","owner_message_id":task,"request_id":"refs-filter-nested","queries":[filtered.clone()]});
    let code=format!("let r=await tools.lsp({args}); while(!r.finished&&!r.steering){{r=await tools.get_operation({{operation_id:r.operation_id,yield_time_ms:1000}});}} return r;");
    let mut nested=client.call("managed_exec",json!({"code":code,"yield_time_ms":1000})).await;
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(30);
    while nested["status"]=="running"{assert!(std::time::Instant::now()<deadline);nested=client.call("managed_wait",json!({"cell_id":nested["cell_id"],"yield_time_ms":1000})).await;}
    assert_eq!(nested["status"],"completed","{nested}");
    let nested:Value=serde_json::from_str(nested["output"][0].as_str().unwrap()).unwrap();
    let filtered_page=&nested["lsp"]["results"][0];
    assert_eq!(filtered_page["matched_visible"],90);assert_eq!(filtered_page["filtered_out"],76);
    assert_eq!(filtered_page["returned"],5);
    assert!(filtered_page["items"].as_array().unwrap().iter().all(|v|v["path"]=="src/refs_a.rs"));
    filtered["cursor"]=filtered_page["next_cursor"].clone();
    let filtered_second=wait_nav(&mut client,json!({"server":"rust-analyzer","owner_message_id":task,"request_id":"refs-filter-page2","queries":[filtered.clone()]})).await;
    assert_eq!(filtered_second["lsp"]["results"][0]["page_offset"],5);
    assert_eq!(filtered_second["lsp"]["results"][0]["returned"],5);
    // Changing the filter or the queried document invalidates a prior cursor.
    filtered["path_prefix"]=json!("src/refs_b.rs");
    let wrong=wait_nav(&mut client,json!({"server":"rust-analyzer","owner_message_id":task,"request_id":"refs-filter-stale","queries":[filtered]})).await;
    assert_eq!(wrong["lsp"]["results"][0]["status"],"stale_cursor");
    fs::write(root.join("src/lib.rs"),format!("{expanded}\n// changed source fingerprint\n")).unwrap();
    let mut stale=marker.clone();stale["cursor"]=json!(initial_cursor);
    let stale=wait_nav(&mut client,json!({"server":"rust-analyzer","owner_message_id":task,"request_id":"refs-source-stale","queries":[stale]})).await;
    assert_eq!(stale["lsp"]["results"][0]["status"],"stale_cursor");
    // Restore the same fixture bytes before continuing the existing didChange test.
    fs::write(root.join("src/lib.rs"),&expanded).unwrap();
    let patch=client.call("managed_apply_patch",json!({"owner_message_id":task,"request_id":"rust-nav-source-edit","yield_time_ms":1000,
        "patch":"*** Begin Patch\n*** Update File: src/lib.rs\n@@\n+// source position shifted by synthetic fixture\n pub fn widget() -> u32 { 42 }\n*** End Patch"})).await;
    assert_eq!(patch["status"],"succeeded","{patch}");
    assert!(fs::read_to_string(root.join("src/lib.rs")).unwrap().starts_with("// source position shifted"));
    let next_args=json!({"server":"rust-analyzer","owner_message_id":task,"request_id":"rust-nav-warm-edited","yield_time_ms":1000,
        "queries":[{"kind":"definition","path":"src/lib.rs","line":2,"column_utf16":widget_col}]});
    let warm=wait_nav(&mut client,next_args.clone()).await;
    let warm_out=&warm["lsp"];
    eprintln!("rust nav cold={}ms warm={}ms",out["elapsed_ms"],warm_out["elapsed_ms"]);
    assert_eq!(warm_out["cold_start"],false,"{warm}");
    assert_eq!(warm_out["analyzer_instance"],initial);
    assert_eq!(warm_out["document_versions"]["src/lib.rs"],3);
    assert_eq!(warm_out["results"][0]["items"][0]["range"]["start"]["line"],1,"didChange must move exact definition");
    let replay=client.call("managed_lsp",next_args.clone()).await;
    assert_eq!(replay["operation_id"],warm["operation_id"]);
    assert_eq!(s.fixture_lsp_idle_count(),1);
    // A foreign transport has no assignment or authority to borrow this resource.
    let mut other=Client::connect_strict(url.clone()).await;
    other.call("managed_connect",json!({"model":"gpt-6.3-astra","wait_ms":0})).await;
    let denied=other.rpc("tools/call",json!({"name":"managed_lsp","arguments":next_args}),false).await;
    assert_eq!(denied["isError"],true);
    // A completed task releases its assignment. A stale idle Worker seat
    // can be reused by an independent fresh runtime, never old task authority.
    client.call("managed_send_message",json!({"request_id":"rust-nav-finished",
        "kind":"final","jsx":"<Document><Text>Synthetic navigation completed.</Text></Document>","finish_through_message_id":task})).await;
    s.lifecycle_test_age_contact(conn["run_id"].as_str().unwrap()).unwrap();
    let mut resumed=Client::connect_strict(url.clone()).await;
    let re=resumed.call("managed_connect",json!({"model":"gpt-6.2-sol","agent_ref":conn["agent_ref"],"slot_id":conn["slot"],"wait_ms":0})).await;
    assert_ne!(re["agent_ref"],conn["agent_ref"]);
    assert_ne!(re["run_id"],conn["run_id"]);
    assert_eq!(re["slot"],conn["slot"]);
    assert!(re["assignment"].is_null());
    assert!(re["messages"].as_array().unwrap().is_empty());
    assert_eq!(client.rpc("tools/call",json!({"name":"managed_status","arguments":{}}),false).await["isError"],true);
    for _ in 0..30{if s.fixture_lsp_idle_count()==0&&s.fixture_lsp_confirmed_stops()>0{break;}tokio::time::sleep(std::time::Duration::from_millis(100)).await;}
    assert_eq!(s.fixture_lsp_idle_count(),0,"ended runtime must revoke parked analyzer");
    assert!(s.fixture_lsp_confirmed_stops()>0,"native Job stop confirmed after reentry");
    let stale=resumed.rpc("tools/call",json!({"name":"managed_lsp","arguments":{"server":"rust-analyzer","owner_message_id":task,
        "queries":[{"kind":"definition","path":"src/lib.rs","line":2,"column_utf16":widget_col}]}}),false).await;
    assert_eq!(stale["isError"],true,"fresh Worker cannot revive completed task authority");
    let assignment=if let Some(id)=re["assignment_id"].as_str(){id.to_owned()}else{s.assign_pool_runtime(re["run_id"].as_str().unwrap(),&chat).unwrap().id};
    let task=s.send_user_composed_to(&chat,Some(&assignment),"New signed navigation after stale seat reallocation",&[],None).unwrap();
    resumed.call("managed_read_inbox",json!({})).await;
    resumed.accept_fixture(json!({"message_id":task})).await;
    let after=wait_nav(&mut resumed,json!({"server":"rust-analyzer","owner_message_id":task,"request_id":"rust-nav-reentry","yield_time_ms":1000,
        "queries":[{"kind":"definition","path":"src/lib.rs","line":2,"column_utf16":widget_col}]})).await;
    assert_eq!(after["lsp"]["cold_start"],true);
    assert_ne!(after["lsp"]["analyzer_instance"],initial);
    // Cargo graph changes must invalidate warm reuse, unlike an ordinary source edit.
    let manifest=root.join("Cargo.toml");let content=fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest,format!("{content}\n# changed graph input fingerprint\n")).unwrap();
    let graph=wait_nav(&mut resumed,json!({"server":"rust-analyzer","owner_message_id":task,"request_id":"rust-nav-graph","yield_time_ms":1000,
        "queries":[{"kind":"definition","path":"src/lib.rs","line":2,"column_utf16":widget_col}]})).await;
    assert_eq!(graph["lsp"]["cold_start"],true);
    assert_ne!(graph["lsp"]["analyzer_instance"],after["lsp"]["analyzer_instance"]);
    let stopped=s.fixture_lsp_confirmed_stops();
    s.set_project_root(&chat,None).unwrap();
    for _ in 0..30{if s.fixture_lsp_idle_count()==0&&s.fixture_lsp_confirmed_stops()>stopped{break;}tokio::time::sleep(std::time::Duration::from_millis(100)).await;}
    assert_eq!(s.fixture_lsp_idle_count(),0,"project root change must revoke parked analyzer");
    assert!(s.fixture_lsp_confirmed_stops()>stopped,"native Job stop confirmed after project switch");
    let stale=resumed.rpc("tools/call",json!({"name":"managed_lsp","arguments":{"server":"rust-analyzer","owner_message_id":task,
        "queries":[{"kind":"definition","path":"src/lib.rs","line":2,"column_utf16":widget_col}]}}),false).await;
    assert_eq!(stale["isError"],true,"old task cannot navigate after project changed");
    s.set_project_root(&chat,Some(&root)).unwrap();
    let access=s.local_managed_host_access(&chat).unwrap();
    s.enable_owner_full_project_commands(&chat,root.to_str().unwrap(),access.profile_id.as_deref()).unwrap();
    let new_task=s.send_user_composed_to(&chat,Some(&assignment),"new signed navigation task",&[],None).unwrap();
    resumed.call("managed_read_inbox",json!({})).await;
    resumed.accept_fixture(json!({"message_id":new_task})).await;
    let cancelled=resumed.call("managed_lsp",json!({"server":"rust-analyzer","owner_message_id":new_task,"request_id":"rust-nav-cancel","yield_time_ms":0,
        "queries":[{"kind":"definition","path":"src/lib.rs","line":2,"column_utf16":widget_col}]})).await;
    assert_eq!(cancelled["finished"],false);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    resumed.call("managed_cancel_operation",json!({"operation_id":cancelled["operation_id"]})).await;
    let mut cancelled=resumed.call("managed_get_operation",json!({"operation_id":cancelled["operation_id"],"yield_time_ms":1000})).await;
    for _ in 0..10{if cancelled["finished"]==true{break;}cancelled=resumed.call("managed_get_operation",json!({"operation_id":cancelled["operation_id"],"yield_time_ms":1000})).await;}
    assert_eq!(cancelled["status"],"cancelled","{cancelled}");
    assert_eq!(s.fixture_lsp_idle_count(),0);
    let restarted=wait_nav(&mut resumed,json!({"server":"rust-analyzer","owner_message_id":new_task,"request_id":"rust-nav-new-task","yield_time_ms":1000,
        "queries":[{"kind":"definition","path":"src/lib.rs","line":2,"column_utf16":widget_col}]})).await;
    assert_eq!(restarted["lsp"]["cold_start"],true);
    let stopped=s.fixture_lsp_confirmed_stops();
    s.begin_app_shutdown();
    assert_eq!(s.fixture_lsp_idle_count(),0);
    assert!(s.fixture_lsp_confirmed_stops()>stopped,"shutdown confirms native Job stop");
    server.abort();
    // Fixture is a generated project beneath the existing checkout target.
    assert_eq!(crate::project_context::canonical_directory(&root).unwrap(),root);
    assert_eq!(root.parent(),Some(target.as_path()));
    assert!(root.file_name().unwrap().to_string_lossy().starts_with("rust-nav-"));
    fs::remove_dir_all(&root).unwrap();
}


#[cfg(all(windows,feature="desktop"))]
async fn wait_nav(client:&mut Client,args:Value)->Value{
    let mut result=client.call("managed_lsp",args).await;
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(130);
    while result["finished"]!=true{
        assert!(std::time::Instant::now()<deadline,"navigation fixture exceeded deadline");
        result=client.call("managed_get_operation",json!({"operation_id":result["operation_id"],"yield_time_ms":1000})).await;
    }
    assert_eq!(result["status"],"succeeded","{result}");
    result
}

#[cfg(all(windows,feature="desktop"))]
#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn lsp_http_clangd_explicit_and_selected_project_scope(){
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let fixture=target.join(format!("lsp-clangd-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&fixture).unwrap();
    let home=fixture.join("home");fs::create_dir(&home).unwrap();
    let default=crate::managed_path::prepare_default_workspace(&home).unwrap();
    let one=fixture.join("one");let two=fixture.join("two");let rust=fixture.join("rust");
    fs::create_dir(&one).unwrap();fs::create_dir(&two).unwrap();fs::create_dir(&rust).unwrap();fs::create_dir(rust.join("src")).unwrap();
    fs::write(one.join("sample.c"),"int widget(void) { return 7; }\nint main(void) { return widget(); }\n").unwrap();
    fs::write(two.join("sample.c"),"// separate project\nint widget(void) { return 9; }\nint main(void) { return widget(); }\n").unwrap();
    fs::write(rust.join("Cargo.toml"),"[package]\nname=\"lsp_multi_fixture\"\nversion=\"0.1.0\"\nedition=\"2021\"\n[workspace]\n").unwrap();
    fs::write(rust.join("Cargo.lock"),"version = 3\n\n[[package]]\nname = \"lsp_multi_fixture\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(rust.join("src/lib.rs"),"pub fn widget()->u32 { 3 }\npub fn use_widget()->u32 { widget() }\n").unwrap();
    // Generated fixture files only; no project copy or live DB.
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    s.install_default_pool_workspace(&default).unwrap();
    let chat=s.create_pool_chat("Synthetic no-project C semantic navigation",false).unwrap();
    s.enable_owner_full_default_commands(&chat,default.to_str().unwrap(),None).unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url=format!("http://{}/mcp",listener.local_addr().unwrap());
    let server=tokio::spawn(super::super::super::super::serve(s.clone(),listener));
    let mut client=Client::connect_strict(url.clone()).await;
    let catalog=client.rpc("tools/list",json!({}),false).await;
    let tools=catalog["tools"].as_array().unwrap();
    assert!(!tools.iter().any(|t|t["name"]=="managed_rust_navigation"));
    let schema=&tools.iter().find(|t|t["name"]=="managed_lsp").unwrap()["inputSchema"];
    assert!(schema["required"].as_array().unwrap().iter().any(|k|k=="server"));
    assert_eq!(schema["properties"]["server"]["enum"],json!(["rust-analyzer","clangd"]));
    let query_schema=&schema["properties"]["queries"]["items"]["oneOf"];
    assert_eq!(query_schema[0]["required"],json!(["kind","path","line","column_utf16"]));
    assert_eq!(query_schema[1]["required"],json!(["kind","query"]));
    assert_eq!(query_schema[2]["required"],json!(["kind","path"]));
    assert_eq!(query_schema[0]["additionalProperties"],false);
    let conn=client.call("managed_connect",json!({"model":"fixture","wait_ms":0})).await;
    let assignment=s.assign_pool_runtime(conn["run_id"].as_str().unwrap(),&chat).unwrap().id;
    let task=s.send_user_composed_to(&chat,Some(&assignment),"Signed synthetic clangd navigation",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;client.accept_fixture(json!({"message_id":task})).await;
    let context=client.call("managed_get_project_context",json!({})).await;
    assert_eq!(context["project_selected"],false);
    assert_eq!(context["lsp"],crate::coding::lsp::capabilities());
    let args=json!({"server":"clangd","owner_message_id":task,"queries":[{"kind":"definition","path":"sample.c","line":1,"column_utf16":24}],"yield_time_ms":1000});
    let missing=client.rpc("tools/call",json!({"name":"managed_lsp","arguments":args.clone()}),false).await;
    assert_eq!(missing["isError"],true,"no-project needs explicit project");
    for invalid in [json!({"owner_message_id":task,"queries":args["queries"]}),json!({"server":"unsupported","owner_message_id":task,"queries":args["queries"]})]{
        assert_eq!(client.rpc("tools/call",json!({"name":"managed_lsp","arguments":invalid}),false).await["isError"],true);
    }
    let mut one_args=args.clone();one_args["project"]=json!(one);one_args["request_id"]=json!("clangd-project-one");
    // Actual public request diagnostics, with no analyzer launch on malformed arguments.
    let mut invalid_column=one_args.clone();
    invalid_column["queries"]=json!([{"kind":"definition","path":"sample.c","line":1,"column":24}]);
    let invalid_cases=[
        (invalid_column.clone(),"unexpected field 'column'; use 'column_utf16'"),
        (with(&one_args,json!({"queries":[{"kind":"definition","path":"sample.c","line":1}]})),"missing required field 'column_utf16'"),
        (with(&one_args,json!({"queries":[{"kind":"definition","path":"sample.c","line":1,"column_utf16":-1}]})),"invalid 'column_utf16'"),
        (with(&one_args,json!({"queries":[{"kind":"workspace_symbols","query":"widget","line":1}]})),"unexpected field 'line'"),
        (with(&one_args,json!({"queries":[{"kind":"diagnostics","path":"sample.c","column_utf16":2}]})),"unexpected field 'column_utf16'"),
    ];
    for (invalid,needle) in invalid_cases{
        let refused=client.rpc("tools/call",json!({"name":"managed_lsp","arguments":invalid}),false).await;
        assert_eq!(refused["isError"],true,"{refused}");
        let detail=refused["structuredContent"]["error"]["message"].as_str().unwrap();
        assert!(detail.contains("managed_lsp.queries[0]")&&detail.contains(needle),"{detail}");
    }
    assert_eq!(s.fixture_lsp_idle_count(),0,"invalid queries never launch an analyzer");
    invalid_column["request_id"]=json!("nested-bad-column");
    let script=format!("try {{await tools.lsp({}); return 'unexpected-success';}} catch(e) {{return String(e.message||e);}}",invalid_column);
    let mut nested_bad=client.call("managed_exec",json!({"code":script,"yield_time_ms":1000})).await;
    let bad_deadline=std::time::Instant::now()+std::time::Duration::from_secs(30);
    while nested_bad["status"]=="running"{
        assert!(std::time::Instant::now()<bad_deadline);
        nested_bad=client.call("managed_wait",json!({"cell_id":nested_bad["cell_id"],"yield_time_ms":1000})).await;
    }
    assert_eq!(nested_bad["status"],"completed","{nested_bad}");
    let detail=nested_bad["output"][0].as_str().unwrap();
    assert!(detail.contains("managed_lsp.queries[0]")&&detail.contains("unexpected field 'column'; use 'column_utf16'"),"{detail}");
    assert_eq!(s.fixture_lsp_idle_count(),0);
    let cold=wait_nav(&mut client,one_args.clone()).await;let nav=&cold["lsp"];
    assert_eq!(nav["results"][0]["items"][0]["path"],"sample.c","{nav}");
    assert_eq!(nav["results"][0]["items"][0]["range"]["start"]["line"],0,"{nav}");
    let mut two_args=args.clone();two_args["project"]=json!(two);two_args["queries"][0]["line"]=json!(2);two_args["request_id"]=json!("clangd-project-two");
    let second=wait_nav(&mut client,two_args.clone()).await;
    assert_eq!(second["lsp"]["results"][0]["items"][0]["range"]["start"]["line"],1,"{second}");
    assert_ne!(second["lsp"]["analyzer_instance"],nav["analyzer_instance"],"distinct project roots cannot share a session");
    assert_eq!(nav["index_ready"],Value::Null,"clangd background index is not asserted");
    assert!(nav["server_capabilities"].is_object(),"{nav}");
    one_args["request_id"]=json!("clangd-project-one-warm");
    let warm=wait_nav(&mut client,one_args.clone()).await;
    assert_eq!(warm["lsp"]["cold_start"],false,"{warm}");
    assert_eq!(warm["lsp"]["analyzer_instance"],nav["analyzer_instance"],"one-two-one must reuse exact first context");
    assert_eq!(s.fixture_lsp_idle_count(),2);
    let rust_result=wait_nav(&mut client,json!({"server":"rust-analyzer","project":rust,"owner_message_id":task,
        "request_id":"same-task-rust","timeout_ms":120000,"yield_time_ms":1000,
        "queries":[{"kind":"definition","path":"src/lib.rs","line":1,"column_utf16":27}]})).await;
    assert_eq!(rust_result["lsp"]["results"][0]["items"][0]["range"]["start"]["line"],0,"{rust_result}");
    assert_eq!(rust_result["lsp"]["index_ready"],true,"{rust_result}");
    assert_ne!(rust_result["lsp"]["analyzer_instance"],nav["analyzer_instance"]);
    one_args["request_id"]=json!("clangd-project-one-after-rust");
    let after_rust=wait_nav(&mut client,one_args).await;
    assert_eq!(after_rust["lsp"]["analyzer_instance"],nav["analyzer_instance"],"different language server must not evict healthy context");
    assert_eq!(s.fixture_lsp_idle_count(),3);
    eprintln!("LSP multi context clangd={} rust={} one-after-rust={}",nav["index_state"],rust_result["lsp"]["index_state"],after_rust["lsp"]["cold_start"]);
    // Code Mode uses exactly the same scope and typed operation as direct calls.
    two_args["request_id"]=json!("clangd-nested");let code=format!("let r=await tools.lsp({}); while(!r.finished&&!r.steering){{r=await tools.get_operation({{operation_id:r.operation_id,yield_time_ms:1000}});}} return r;",two_args);
    let mut nested=client.call("managed_exec",json!({"code":code,"yield_time_ms":1000})).await;
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(130);
    while nested["status"]=="running"{assert!(std::time::Instant::now()<deadline);nested=client.call("managed_wait",json!({"cell_id":nested["cell_id"],"yield_time_ms":1000})).await;}
    assert_eq!(nested["status"],"completed","{nested}");
    let nested:Value=serde_json::from_str(nested["output"][0].as_str().unwrap()).unwrap();
    assert_eq!(nested["lsp"]["results"][0]["items"][0]["range"]["start"]["line"],1,"{nested}");
    // Owner policy can revoke a detached target without touching other warm contexts.
    let policy_chat=s.create_pool_chat("Synthetic project policy",false).unwrap();
    s.set_project_root(&policy_chat,Some(&one)).unwrap();
    let stopped=s.fixture_lsp_confirmed_stops();
    s.set_pool_project_write_forbidden(&policy_chat,one.to_str().unwrap(),true).unwrap();
    for _ in 0..40{if s.fixture_lsp_idle_count()==2&&s.fixture_lsp_confirmed_stops()>stopped{break;}tokio::time::sleep(std::time::Duration::from_millis(100)).await;}
    assert_eq!(s.fixture_lsp_idle_count(),2,"revoked target must stop only its own context");
    assert!(s.fixture_lsp_confirmed_stops()>stopped,"revoked target Job stopped");
    let mut denied=args.clone();denied["project"]=json!(one);denied["request_id"]=json!("revoked-clangd-target");
    assert_eq!(client.rpc("tools/call",json!({"name":"managed_lsp","arguments":denied}),false).await["isError"],true);
    s.set_pool_project_write_forbidden(&policy_chat,one.to_str().unwrap(),false).unwrap();
    // Change the selected root, requiring a newly signed task and explicit Full.
    s.set_project_root(&chat,Some(&one)).unwrap();
    let access=s.local_managed_host_access(&chat).unwrap();
    s.enable_owner_full_project_commands(&chat,one.to_str().unwrap(),access.profile_id.as_deref()).unwrap();
    let task=s.send_user_composed_to(&chat,Some(&assignment),"New signed selected-project C navigation",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;client.accept_fixture(json!({"message_id":task})).await;
    let mut selected=args;selected["owner_message_id"]=json!(task);selected["request_id"]=json!("clangd-selected");
    let selected_result=wait_nav(&mut client,selected.clone()).await;
    assert_eq!(selected_result["lsp"]["results"][0]["items"][0]["range"]["start"]["line"],0,"{selected_result}");
    selected["project"]=json!(two);selected["request_id"]=json!("clangd-outside");
    assert_eq!(client.rpc("tools/call",json!({"name":"managed_lsp","arguments":selected}),false).await["isError"],true);
    s.begin_app_shutdown();server.abort();
    assert_eq!(crate::project_context::canonical_directory(&fixture).unwrap(),fixture);
    assert_eq!(fixture.parent(),Some(target.as_path()));assert!(fixture.file_name().unwrap().to_string_lossy().starts_with("lsp-clangd-"));
    fs::remove_dir_all(&fixture).unwrap();
}

#[cfg(all(windows,feature="desktop"))]
#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn lsp_http_scheduler_independent_reads_and_queue_visibility(){
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    let chat=s.create_pool_chat("Synthetic LSP scheduler",false).unwrap();
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url=format!("http://{}/mcp",listener.local_addr().unwrap());
    let server=tokio::spawn(super::super::super::super::serve(s.clone(),listener));
    let mut client=Client::connect_strict(url).await;
    let conn=client.call("managed_connect",json!({"model":"fixture","wait_ms":0})).await;
    let assignment=s.assign_pool_runtime(conn["run_id"].as_str().unwrap(),&chat).unwrap().id;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("lsp-schedule-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("Cargo.toml"),"[package]\nname=\"lsp_schedule_fixture\"\nversion=\"0.1.0\"\nedition=\"2021\"\n\n[workspace]\n").unwrap();
    fs::write(root.join("Cargo.lock"),"version = 3\n\n[[package]]\nname = \"lsp_schedule_fixture\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(root.join("src/lib.rs"),"pub fn synthetic_widget() -> u32 { 42 }\n").unwrap();
    fs::write(root.join("marker.txt"),"independent typed read").unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    s.enable_owner_full_project_commands(&chat,root.to_str().unwrap(),None).unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let task=s.send_user_composed_to(&chat,Some(&assignment),"signed scheduler fixture",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(json!({"message_id":task})).await;
    let lsp=|id:&str|json!({"server":"rust-analyzer","owner_message_id":task,"request_id":id,"timeout_ms":120000,"yield_time_ms":0,
        "queries":[{"kind":"workspace_symbols","query":"synthetic_widget"}]});
    let gate=s.fixture_gate_next_proxy();
    let first=client.call("managed_lsp",lsp("lsp-scheduler-first")).await;
    let mid=first["operation_id"].clone();
    tokio::time::timeout(std::time::Duration::from_secs(3),async{while !gate.entered(){tokio::time::sleep(std::time::Duration::from_millis(10)).await;}}).await.unwrap();
    let reserved=client.call("managed_get_operation",json!({"operation_id":mid,"yield_time_ms":0})).await;
    assert_eq!(reserved["execution_phase"],"reserved","{reserved}");
    assert!(reserved["queued_seconds"].is_number());
    let second=client.call("managed_lsp",lsp("lsp-scheduler-second")).await;
    assert_eq!(second["execution_phase"],"queued","{second}");
    assert_eq!(second["queue_reason"],"conflicting_operation_active");
    assert_eq!(second["next_action"],"wait");
    let command=client.call("managed_exec_command",json!({"cmd":"echo synthetic-queued","owner_message_id":task,"request_id":"shell-behind-lsp","yield_time_ms":0})).await;
    assert_eq!(command["execution_phase"],"queued","{command}");
    assert!(matches!(command["queue_reason"].as_str(),Some("conflicting_operation_active"|"earlier_conflicting_operation")));
    // Nested calls use the actual Code Mode tool transport. They must complete
    // before the earlier effect's reservation is released (no shell inference).
    let nested=client.call("managed_exec",json!({"code":"const v = await Promise.all([tools.read_file({path:'marker.txt'}),tools.read_file({path:'src/lib.rs'})]); text(v.map(x=>x.output).join('|'));","yield_time_ms":10000})).await;
    assert!(nested["output"].to_string().contains("independent typed read"),"{nested}");
    assert!(nested["output"].to_string().contains("synthetic_widget"),"{nested}");
    assert_eq!(nested["operation_ids"].as_array().unwrap().len(),2);
    let still=client.call("managed_get_operation",json!({"operation_id":mid,"yield_time_ms":0})).await;
    assert_eq!(still["execution_phase"],"reserved");
    client.call("managed_cancel_operation",json!({"operation_id":command["operation_id"]})).await;
    client.call("managed_cancel_operation",json!({"operation_id":second["operation_id"]})).await;
    gate.release();
    // The test gate only proved reservation overlap. After release, exercise
    // the real analyzer entrypoint and independently observe a typed read while
    // the earlier operation is admitted/running, if the cold run lasts long enough.
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(130);
    let mut observed=client.call("managed_get_operation",json!({"operation_id":mid,"yield_time_ms":0})).await;
    while observed["execution_phase"]=="reserved"{assert!(std::time::Instant::now()<deadline);observed=client.call("managed_get_operation",json!({"operation_id":mid,"yield_time_ms":0})).await;}
    let read=client.call("managed_read_file",json!({"path":"marker.txt"})).await;
    assert_eq!(read["output"],"independent typed read");
    assert_eq!(read["execution_phase"],"terminal");
    let mut result=client.call("managed_get_operation",json!({"operation_id":mid,"yield_time_ms":0})).await;
    eprintln!("LSP operation around independent read: before={} after={}; child spawn not inferred from admission",observed["execution_phase"],result["execution_phase"]);
    while result["finished"]!=true{assert!(std::time::Instant::now()<deadline);result=client.call("managed_get_operation",json!({"operation_id":mid,"yield_time_ms":1000})).await;}
    assert_eq!(result["status"],"succeeded","{result}");
    assert_eq!(result["execution_phase"],"terminal");
    assert!(result["lsp"]["results"][0]["items"].as_array().unwrap().iter().any(|x|x.to_string().contains("synthetic_widget")),"{result}");
    s.begin_app_shutdown(); server.abort();
}

#[cfg(all(windows,feature="desktop"))]
#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn comparable_limits_lsp_http_100k_line_document(){
    let(s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("large-lsp-{}",uuid::Uuid::new_v4()));fs::create_dir(&root).unwrap();fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("Cargo.toml"),"[package]\nname=\"large_lsp_fixture\"\nversion=\"0.1.0\"\nedition=\"2021\"\n[workspace]\n").unwrap();
    fs::write(root.join("Cargo.lock"),"version = 3\n\n[[package]]\nname = \"large_lsp_fixture\"\nversion = \"0.1.0\"\n").unwrap();
    let mut source=String::from("pub struct DurableModelDelta { pub value: u32 }\n");source.push_str(&"// synthetic large document, not project data, padding 0123456789\n".repeat(99_998));source.push_str("pub fn inspect(x: DurableModelDelta) -> u32 { x.value }\n");assert_eq!(source.lines().count(),100_000);assert!(source.len()>4*1024*1024);fs::write(root.join("src/lib.rs"),source).unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();s.enable_owner_full_project_commands(&chat,root.to_str().unwrap(),None).unwrap();s.authorize_synthetic_owner_for_acceptance();
    let task=s.send_user_composed_to(&chat,base["assignment_id"].as_str(),"signed large source navigation",&[],None).unwrap();client.call("managed_read_inbox",json!({})).await;client.accept_fixture(json!({"message_id":task})).await;
    let mut result=client.call("managed_lsp",json!({"server":"rust-analyzer","owner_message_id":task,"request_id":"large-document","timeout_ms":120000,"yield_time_ms":1000,"queries":[{"kind":"hover","path":"src/lib.rs","line":99999,"column_utf16":19},{"kind":"definition","path":"src/lib.rs","line":99999,"column_utf16":19},{"kind":"hover","path":"src/lib.rs","line":999999,"column_utf16":0}]})).await;
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(130);
    while result["finished"]!=true{assert!(std::time::Instant::now()<deadline);result=client.call("managed_get_operation",json!({"operation_id":result["operation_id"],"yield_time_ms":1000})).await;}
    assert_eq!(result["status"],"succeeded","{result}");let out=&result["lsp"];assert!(!out["results"][0]["items"].as_array().unwrap().is_empty(),"{out}");assert_eq!(out["results"][1]["items"][0]["path"],"src/lib.rs");assert_eq!(out["results"][1]["items"][0]["range"]["start"]["line"],0);assert_eq!(out["batch_status"],"partial");assert_eq!(out["results"][2]["status"],"invalid_position");assert_eq!(out["results"][2]["query_index"],2);assert_eq!(out["results"][2]["max_line"],100000);
    let mut invalid=client.call("managed_lsp",json!({"server":"rust-analyzer","owner_message_id":task,"request_id":"invalid-large-document","yield_time_ms":1000,"queries":[{"kind":"hover","path":"src/lib.rs","line":999999,"column_utf16":0}]})).await;
    while invalid["finished"]!=true{invalid=client.call("managed_get_operation",json!({"operation_id":invalid["operation_id"],"yield_time_ms":1000})).await;}
    assert_eq!(invalid["status"],"failed","{invalid}");assert_eq!(invalid["error"]["code"],"invalid_lsp_positions");assert_eq!(invalid["lsp"]["results"][0]["reason"],"line_out_of_range");
    s.begin_app_shutdown();server.abort();fs::remove_dir_all(root).unwrap();
}
