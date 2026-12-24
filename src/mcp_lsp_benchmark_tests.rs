use super::*;

// Read-only measurement on the existing checkout, never a project copy or live
// Agent Chat database. A synthetic signed route uses the actual native HTTP MCP.
#[cfg(all(windows,feature="desktop"))]
#[tokio::test(flavor="multi_thread",worker_threads=3)]
#[ignore="explicit benchmark on current checkout, run with authorized child TEMP/TMP"]
async fn lsp_http_actual_checkout_latency(){
    let root=crate::project_context::canonical_directory(&std::env::current_dir().unwrap()).unwrap();
    assert!(root.join("src/mcp_coding.rs").is_file()&&root.join("src/store/process_observation.rs").is_file());
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    struct Close(Store);impl Drop for Close{fn drop(&mut self){self.0.begin_app_shutdown();}}
    let _close=Close(s.clone());
    let chat=s.create_pool_chat("Synthetic actual-checkout semantic timing",false).unwrap();
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url=format!("http://{}/mcp",listener.local_addr().unwrap());
    let server=tokio::spawn(super::super::super::super::serve(s.clone(),listener));
    let mut client=Client::connect_strict(url).await;
    let conn=client.call("managed_connect",json!({"model":"gpt-6.3-astra","wait_ms":0})).await;
    let assignment=s.assign_pool_runtime(conn["run_id"].as_str().unwrap(),&chat).unwrap().id;
    s.set_project_root(&chat,Some(&root)).unwrap();
    s.enable_owner_full_project_commands(&chat,root.to_str().unwrap(),None).unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let task=s.send_user_composed_to(&chat,Some(&assignment),"Synthetic read-only semantic timing fixture",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(json!({"message_id":task})).await;
    let at=|path:&str,needle:&str|{
        let source=fs::read_to_string(root.join(path)).unwrap();
        let (line,text)=source.lines().enumerate().find(|(_,l)|l.contains(needle)).unwrap();
        let column=text[..text.find(needle).unwrap()].encode_utf16().count();
        (line,column)
    };
    let (call_line,call_col)=at("src/mcp_coding.rs","managed_find_recorded_output");
    let (def_line,def_col)=at("src/store/process_observation.rs","managed_find_recorded_output");
    let queries=[("cold_definition",json!({"kind":"definition","path":"src/mcp_coding.rs","line":call_line,"column_utf16":call_col})),
        ("warm_references",json!({"kind":"references","path":"src/store/process_observation.rs","line":def_line,"column_utf16":def_col})),
        ("warm_definition",json!({"kind":"definition","path":"src/mcp_coding.rs","line":call_line,"column_utf16":call_col}))];
    let mut first=None;
    for (i,(name,query)) in queries.into_iter().enumerate(){
        let start=std::time::Instant::now();
        let mut result=client.call("managed_lsp",json!({"server":"rust-analyzer","owner_message_id":task,"request_id":format!("actual-lsp-{i}"),"queries":[query],"timeout_ms":120000,"yield_time_ms":1000})).await;
        let deadline=std::time::Instant::now()+Duration::from_secs(130);
        while result["finished"]!=true{
            assert!(std::time::Instant::now()<deadline,"semantic operation did not settle");
            result=client.call("managed_get_operation",json!({"operation_id":result["operation_id"],"yield_time_ms":1000})).await;
        }
        let wall_ms=start.elapsed().as_secs_f64()*1000.;
        assert_eq!(result["status"],"succeeded","{result}");
        let nav=&result["lsp"];
        eprintln!("ACTUAL_NAV {} {}",name,json!({"wall_ms":wall_ms,"elapsed_ms":nav["elapsed_ms"],"index_ready_ms":nav["index_ready_ms"],"graph_fingerprint_before_ms":nav["graph_fingerprint_before_ms"],"graph_fingerprint_after_ms":nav["graph_fingerprint_after_ms"],"operation_elapsed_ms":nav["operation_elapsed_ms"],"cold_start":nav["cold_start"],"cache_retained":nav["cache_retained"],"index_health":nav["index_health"],"count":nav["results"][0]["items"].as_array().unwrap().len()}));
        assert_eq!(nav["cold_start"],i==0,"{nav}");
        assert_eq!(nav["cache_retained"],true,"{nav}");
        if let Some(id)=&first{assert_eq!(&nav["analyzer_instance"],id);}else{first=Some(nav["analyzer_instance"].clone());}
        let items=nav["results"][0]["items"].as_array().unwrap();
        assert!(items.iter().any(|r|r["path"]=="src/store/process_observation.rs"&&r["range"]["start"]["line"]==def_line),"{nav}");
        if i==1{assert!(items.iter().any(|r|r["path"]=="src/mcp_coding.rs"&&r["range"]["start"]["line"]==call_line),"{nav}");}
    }
    s.begin_app_shutdown();assert_eq!(s.fixture_lsp_idle_count(),0);
    server.abort();
}
