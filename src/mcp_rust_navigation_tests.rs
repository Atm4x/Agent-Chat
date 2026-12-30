use super::*;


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
    let args=json!({"server":"clangd","queries":[{"kind":"definition","path":"sample.c","line":1,"column_utf16":24}],"yield_time_ms":1000});
    let missing=client.rpc("tools/call",json!({"name":"managed_lsp","arguments":args.clone()}),false).await;
    assert_eq!(missing["isError"],true,"no-project needs explicit project");
    for invalid in [json!({"queries":args["queries"]}),json!({"server":"unsupported","queries":args["queries"]})]{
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
    let rust_result=wait_nav(&mut client,json!({"server":"rust-analyzer","project":rust,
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
    let mut selected=args;selected["request_id"]=json!("clangd-selected");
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
    let lsp=|id:&str|json!({"server":"rust-analyzer","request_id":id,"timeout_ms":120000,"yield_time_ms":0,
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
    let command=client.call("managed_exec_command",json!({"cmd":"echo synthetic-queued","request_id":"shell-behind-lsp","yield_time_ms":0})).await;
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
    let mut result=client.call("managed_lsp",json!({"server":"rust-analyzer","request_id":"large-document","timeout_ms":120000,"yield_time_ms":1000,"queries":[{"kind":"hover","path":"src/lib.rs","line":99999,"column_utf16":19},{"kind":"definition","path":"src/lib.rs","line":99999,"column_utf16":19},{"kind":"hover","path":"src/lib.rs","line":999999,"column_utf16":0}]})).await;
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(130);
    while result["finished"]!=true{assert!(std::time::Instant::now()<deadline);result=client.call("managed_get_operation",json!({"operation_id":result["operation_id"],"yield_time_ms":1000})).await;}
    assert_eq!(result["status"],"succeeded","{result}");let out=&result["lsp"];assert!(!out["results"][0]["items"].as_array().unwrap().is_empty(),"{out}");assert_eq!(out["results"][1]["items"][0]["path"],"src/lib.rs");assert_eq!(out["results"][1]["items"][0]["range"]["start"]["line"],0);assert_eq!(out["batch_status"],"partial");assert_eq!(out["results"][2]["status"],"invalid_position");assert_eq!(out["results"][2]["query_index"],2);assert_eq!(out["results"][2]["max_line"],100000);
    let mut invalid=client.call("managed_lsp",json!({"server":"rust-analyzer","request_id":"invalid-large-document","yield_time_ms":1000,"queries":[{"kind":"hover","path":"src/lib.rs","line":999999,"column_utf16":0}]})).await;
    while invalid["finished"]!=true{invalid=client.call("managed_get_operation",json!({"operation_id":invalid["operation_id"],"yield_time_ms":1000})).await;}
    assert_eq!(invalid["status"],"failed","{invalid}");assert_eq!(invalid["error"]["code"],"invalid_lsp_positions");assert_eq!(invalid["lsp"]["results"][0]["reason"],"line_out_of_range");
    s.begin_app_shutdown();server.abort();fs::remove_dir_all(root).unwrap();
}
