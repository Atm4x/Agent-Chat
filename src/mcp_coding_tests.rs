use super::*;
use std::fs;

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn coding_roundtrip_and_steering() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let cwd = root.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let cwd = crate::project_context::canonical_directory(&cwd).unwrap();
    let outside=root.join("outside.txt");
    let source=cwd.join("code.txt");
    fs::write(&outside,"not visible").unwrap();
    fs::write(&source,"first\r\nsecond\r\n").unwrap();
    let s = Store::open_with_desktop(Path::new(":memory:"), true).unwrap();
    let chat = s.create_pool_chat("Coding", false).unwrap();
    s.set_project_root(&chat, Some(&cwd)).unwrap();
    let (agent_ref,secret)=s.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
    let runtime=s.connect_agent_identity(&agent_ref,&secret,None).unwrap();
    let run=runtime.run_id.clone();
    let id=s.assign_pool_runtime(&run,&chat).unwrap().id;
    let base = json!({"run_id":run,"runtime_token":runtime.runtime_token,"assignment_id":id});
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let server = tokio::spawn(super::super::super::serve(s.clone(), listener));
    let mut client = Client::connect(url).await;
    let catalog = client.rpc("tools/list", json!({}), false).await;
    #[cfg(feature = "desktop")]
    for name in crate::codex_mcp::TOOLS {
        assert!(
            catalog["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["name"] == name),
            "{name}"
        );
    }
    let outside_read=client.call("managed_read_file",with(&base,json!({"path":"../outside.txt"}))).await;
    assert_eq!(outside_read["status"],"failed","{outside_read}");
    assert!(!outside_read.to_string().contains("not visible"));
    let disabled=client.rpc("tools/call",json!({"name":"managed_exec_command","arguments":with(&base,json!({"cmd":"echo fixture","owner_message_id":999}))}),false).await;
    assert_eq!(disabled["isError"],true,"an agent credential is not a shell grant");
    let read=client.call("managed_read_file",with(&base,json!({"path":"code.txt","offset":2}))).await;
    assert_eq!(read["output"], "second\r\n", "{read}");
    assert!(read["exit_code"].is_null());
    assert_eq!(read["finished"],true);
    let listing = client
        .call("managed_list_dir", with(&base, json!({"path":"."})))
        .await;
    assert!(listing["directory_entries"].as_array().unwrap().iter().any(|entry|entry=="code.txt"));
    let body="*** Begin Patch\n*** Update File: code.txt\n@@\n first\n-second\n+changed\n*** End Patch";
    let unsigned=s.send_user_composed_to(&chat,Some(&id),"unsigned fixture",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    s.ack_managed_message(&run,&runtime.runtime_token,&id,unsigned).unwrap();
    let refused=client.rpc("tools/call",json!({"name":"managed_apply_patch","arguments":with(&base,json!({"request_id":"unsigned","owner_message_id":unsigned,"patch":body}))}),false).await;
    assert_eq!(refused["isError"],true);
    s.authorize_synthetic_owner_for_acceptance();
    let task=s.send_user_composed_to(&chat,Some(&id),"signed fixture",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    s.ack_managed_message(&run,&runtime.runtime_token,&id,task).unwrap();
    let patch = with(&base,json!({"request_id":"patch-1","owner_message_id":task,"patch":body}));
    let first = client.call("managed_apply_patch", patch.clone()).await;
    assert_eq!(first["status"], "succeeded", "{first}");
    assert_eq!(
        fs::read_to_string(&source).unwrap(),
        "first\r\nchanged\r\n"
    );
    let replay = client.call("managed_apply_patch", patch.clone()).await;
    assert_eq!(replay["operation_id"], first["operation_id"]);
    let img = cwd.join("example.png");
    image::RgbImage::new(4, 4).save(&img).unwrap();
    let preview = client
        .rpc(
            "tools/call",
            json!({"name":"managed_view_image","arguments":with(&base,json!({"path":"example.png"}))}),
            false,
        )
        .await;
    assert!(
        preview["content"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["type"] == "image"),
        "{preview}"
    );
    s.fixture_grant_managed_host(&chat,"host_parallel").unwrap();
    let host_task=s.send_user_composed_to(&chat,Some(&id),"signed host fixture",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    s.ack_managed_message(&run,&runtime.runtime_token,&id,host_task).unwrap();
    let cmd = if cfg!(windows) {
        "Write-Output 'started'; Start-Sleep -Seconds 2; Write-Output 'done'"
    } else {
        "echo started; sleep 2; echo done"
    };
    let start = client
        .call(
            "managed_exec_command",
            with(&base, json!({"cmd":cmd,"owner_message_id":host_task,"yield_time_ms":1})),
        )
        .await;
    let sid = start["session_id"].as_i64().unwrap();
    let poll = with(
        &base,
        json!({"session_id":sid,"chars":"","yield_time_ms":5000}),
    );
    // This scenario covers a wait on an *already launched* process. A
    // scheduler reservation is not that proof; under CPU load PowerShell can
    // still be launching after the hardcoded steering delay below.
    tokio::time::timeout(Duration::from_secs(8),async{
        loop {
            let view=client.call("managed_get_operation",with(&base,json!({"operation_id":sid}))).await;
            if view["execution_phase"]=="running"{break;}
            assert_ne!(view["finished"],true,"process ended before the steering fixture was ready");
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    }).await.expect("process did not actually launch before the steering test");
    let steering = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        s.send_user_composed_to(&chat, Some(&id), "change course", &[], None)
            .unwrap()
    };
    let (wake, msg) = tokio::join!(client.call("managed_write_stdin", poll.clone()), steering);
    assert_eq!(wake["steering"]["pending_message_id"], msg, "{wake}");
    assert_eq!(wake["session_id"], sid);
    assert_eq!(wake["wait_reason"],"steering");
    let blocked=client.rpc("tools/call",json!({"name":"managed_apply_patch","arguments":with(&patch,json!({"request_id":"stale","patch":"*** Begin Patch\n*** Delete File: code.txt\n*** End Patch"}))}),false).await;
    assert_eq!(blocked["isError"],true,"{blocked}");
    assert!(blocked.to_string().contains("STEERING_REQUIRED"));
    assert_eq!(blocked["structuredContent"]["error"]["code"],"steering_required");
    assert_eq!(blocked["structuredContent"]["steering"]["pending_message_id"],msg);
    assert!(source.exists());
    let inbox = client.call("managed_read_inbox", base.clone()).await;
    assert_eq!(inbox["messages"][0]["id"], msg, "{inbox}");
    s.ack_managed_message(&run, &runtime.runtime_token, &id, msg)
        .unwrap();
    let end = client.call("managed_write_stdin", poll).await;
    assert_eq!(end["exit_code"], 0, "{end}");
    assert!(end["output"].as_str().unwrap().contains("done"));
    assert!(end["steering"].is_null());
    assert_eq!(end["wait_reason"],"finished");
    let cmd=if cfg!(windows){"[Console]::Error.WriteLine('fixture-error'); exit 7"}else{"echo fixture-error >&2; exit 7"};
    let failed=client.call("managed_exec_command",with(&base,json!({"cmd":cmd,"owner_message_id":msg}))).await;
    assert_eq!(failed["status"],"failed","{failed}");
    assert_eq!(failed["exit_code"],7,"{failed}");
    assert_eq!(failed["error"]["code"],"process_exit");
    assert!(failed["output"].as_str().unwrap().contains("fixture-error"));
    let cmd = if cfg!(windows) {
        "[Console]::ReadLine()"
    } else {
        "read x; echo \"$x\""
    };
    let input = client
        .call(
            "managed_exec_command",
            with(
                &base,
                json!({"cmd":cmd,"owner_message_id":msg,"pipe_input":true,"yield_time_ms":500,"timeout_ms":5000}),
            ),
        )
        .await;
    let echoed = client
        .call(
            "managed_write_stdin",
            with(
                &base,
                json!({"session_id":input["session_id"],"chars":"sample\n","yield_time_ms":4000}),
            ),
        )
        .await;
    assert!(
        echoed["output"].as_str().unwrap().contains("sample"),
        "{echoed}"
    );
    server.abort();
    fs::remove_file(img).unwrap();
    fs::remove_file(outside).unwrap();
    fs::remove_file(source).unwrap();
    fs::remove_dir(cwd).unwrap();
    fs::remove_dir(root).unwrap();
}

async fn coding_fixture() -> (
    Store,
    Client,
    Value,
    String,
    tokio::task::JoinHandle<impl Send>,
) {
    let s = Store::open_with_desktop(Path::new(":memory:"), true).unwrap();
    let chat = s.create_pool_chat("Mode", false).unwrap();
    let (agent_ref,secret)=s.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
    let runtime=s.connect_agent_identity(&agent_ref,&secret,None).unwrap();
    let run=runtime.run_id.clone();
    let id=s.assign_pool_runtime(&run,&chat).unwrap().id;
    let base = json!({"run_id":run,"runtime_token":runtime.runtime_token,"assignment_id":id});
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let server = tokio::spawn(super::super::super::serve(s.clone(), listener));
    (s, Client::connect(url).await, base, chat, server)
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn exit_wait_short_output_long_deadline_and_cursor_no_replay(){
    let (s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-wait-exit-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    s.fixture_grant_managed_host(&chat,"host").unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let signed=s.send_user_composed_to(&chat,base["assignment_id"].as_str(),"signed exit wait fixture",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
    let tools=client.rpc("tools/list",json!({}),false).await;
    let tool=tools["tools"].as_array().unwrap().iter().find(|t|t["name"]=="managed_exec_command").unwrap();
    assert_eq!(tool["inputSchema"]["properties"]["wait_until"]["enum"],json!(["output","exit"]));
    let args=|cmd:&str,yield_ms:u64,timeout:u64|with(&base,json!({"cmd":cmd,"owner_message_id":signed,
        "request_id":uuid::Uuid::new_v4().to_string(),"wait_until":"exit","timeout_ms":timeout,"yield_time_ms":yield_ms}));
    let short=if cfg!(windows){"Write-Output 'SHORT'; [Console]::Error.WriteLine('ERR'); exit 7"}else{"printf SHORT; printf ERR >&2; exit 7"};
    let result=client.call("managed_exec_command",args(short,5000,10000)).await;
    assert_eq!(result["wait_reason"],"finished","{result}");
    assert_eq!(result["exit_code"],7,"{result}");
    assert!(result["output_delta"]["stdout"]["data"].as_str().unwrap().contains("SHORT"));
    assert!(result["output_delta"]["stderr"]["data"].as_str().unwrap().contains("ERR"));
    assert_eq!(result["has_more_output"],false);
    let echo=if cfg!(windows){"Write-Output 'OK'"}else{"printf OK"};
    let same=args(echo,5000,10000);
    let result=client.call("managed_exec_command",same.clone()).await;
    assert_eq!(result["exit_code"],0,"{result}");
    assert!(result["output_delta"]["stdout"]["data"].as_str().unwrap().contains("OK"));
    let replay=client.call("managed_exec_command",same).await;
    assert_eq!(replay["operation_id"],result["operation_id"]);

    let noisy=if cfg!(windows){"Write-Output ('X' * 200); [Console]::Error.WriteLine('TAIL')"}else{"printf '%0200d' 0; printf TAIL >&2"};
    let r=client.call("managed_exec_command",with(&args(noisy,5000,10000),json!({"output_window_bytes":16}))).await;
    assert_eq!(r["exit_code"],0,"{r}");
    assert_eq!(r["has_more_output"],true);
    let tail=client.call("managed_write_stdin",with(&base,json!({"session_id":r["operation_id"],"chars":"",
        "output_cursor":r["next_output_cursor"],"yield_time_ms":0}))).await;
    assert_eq!(tail["has_more_output"],false,"{tail}");

    let slow=if cfg!(windows){"Write-Output 'START'; Start-Sleep -Seconds 8"}else{"printf START; sleep 8"};
    let r=client.call("managed_exec_command",args(slow,700,15000)).await;
    assert_eq!(r["wait_reason"],"deadline","{r}");
    assert_eq!(r["finished"],false);
    let id=r["operation_id"].clone();
    client.call("managed_cancel_operation",with(&base,json!({"operation_id":id}))).await;
    let deadline=tokio::time::Instant::now()+Duration::from_secs(5);
    loop{
        let r=client.call("managed_write_stdin",with(&base,json!({"session_id":id,"chars":"","yield_time_ms":100}))).await;
        if r["finished"]==true {assert_eq!(r["status"],"cancelled","{r}");break;}
        assert!(tokio::time::Instant::now()<deadline,"{r}");
    }
    let timed=client.call("managed_exec_command",args(slow,5000,1000)).await;
    assert_eq!(timed["wait_reason"],"finished","{timed}");
    assert_eq!(timed["finished"],true);
    assert_ne!(timed["exit_code"],0);
    assert_eq!(timed["status"],"unknown","timed-out process effects must remain unknown: {timed}");
    server.abort();
    fs::remove_dir(&root).unwrap();
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn managed_process_proves_launch_quiet_byte_cursor_retry_and_durable_copy() {
    let (s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-output-cursor-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("probe.py"),r#"import sys
sys.stdin.readline()
sys.stdout.buffer.write(b'first|extra')
sys.stdout.buffer.flush()
sys.stderr.buffer.write(b'\xffE')
sys.stderr.buffer.flush()
sys.stdin.readline()
sys.stdout.buffer.write(b'SECOND')
sys.stdout.buffer.flush()
sys.exit(7)
"#).unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    s.fixture_grant_managed_host(&chat,"host").unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let aid=base["assignment_id"].as_str().unwrap();
    let signed=s.send_user_composed_to(&chat,Some(aid),"signed output observation fixture",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
    let mut writer=Client::connect(client.url.clone()).await;
    let gate=s.fixture_gate_next_proxy();
    let zero=json!({"stdout":0,"stderr":0});
    let request=with(&base,json!({"cmd":"python -u probe.py","owner_message_id":signed,
        "request_id":"fixture-output-cursor","pipe_input":true,"timeout_ms":20000,
        "yield_time_ms":0,"output_cursor":zero}));
    let bad_start=client.rpc("tools/call",json!({"name":"managed_exec_command","arguments":
        with(&request,json!({"output_cursor":{"stdout":1,"stderr":0}}))}),false).await;
    assert_eq!(bad_start["isError"],true,"A future initial cursor must not dispatch the command");
    let launching=client.call("managed_exec_command",request).await;
    assert_eq!(launching["status"],"launching","{launching}");
    assert_eq!(launching["execution_phase"],"launching");
    assert!(launching["process_elapsed_seconds"].is_null()&&launching["last_output_age_seconds"].is_null());
    #[cfg(feature="desktop")]
    {
        let profile=s.local_managed_host_access(&chat).unwrap();
        let mode=s.set_managed_host_parallel(&chat,&profile.root.unwrap(),profile.source,&profile.profile_id.unwrap(),true);
        assert_eq!(mode.unwrap_err(),"Wait for active local commands before changing parallel scheduling");
    }
    let mid=launching["session_id"].as_i64().unwrap();
    let poll=with(&base,json!({"session_id":mid,"chars":"","output_cursor":zero,"output_window_bytes":5,"yield_time_ms":75}));
    let held=client.call("managed_write_stdin",poll.clone()).await;
    assert_eq!(held["wait_reason"],"deadline","{held}");
    assert_eq!(held["next_output_cursor"],zero);
    assert!(held["poll_wall_time_seconds"].as_f64().unwrap()>=0.05);
    let read_only=with(&base,json!({"operation_id":mid,"output_cursor":zero,"output_window_bytes":5,"yield_time_ms":15}));
    let observed=client.call("managed_get_operation",read_only.clone()).await;
    assert_eq!(observed["operation_id"],mid);
    assert_eq!(observed["next_output_cursor"],zero);
    assert_eq!(observed["wait_reason"],"deadline");
    let unexpected=client.rpc("tools/call",json!({"name":"managed_get_operation","arguments":
        with(&read_only,json!({"chars":"should-not-reach-process\n"}))}),false).await;
    assert_eq!(unexpected["isError"],true);
    assert!(gate.entered());
    gate.release();
    let deadline=tokio::time::Instant::now()+Duration::from_secs(8);
    loop {
        let quiet=client.call("managed_write_stdin",poll.clone()).await;
        if quiet["execution_phase"]=="running" {
            assert_eq!(quiet["wait_reason"],"deadline","{quiet}");
            assert!(quiet["process_elapsed_seconds"].is_number()&&quiet["last_output_age_seconds"].is_null());
            break;
        }
        assert!(tokio::time::Instant::now()<deadline&&quiet["finished"]==false,"{quiet}");
    }
    let bad_input=writer.rpc("tools/call",json!({"name":"managed_write_stdin","arguments":
        with(&poll,json!({"chars":"wrong\n","output_cursor":{"stdout":2,"stderr":0}}))}),false).await;
    assert_eq!(bad_input["isError"],true);
    let still_quiet=client.call("managed_write_stdin",poll.clone()).await;
    assert_eq!(still_quiet["wait_reason"],"deadline","An invalid cursor must not deliver stdin");
    let wait=with(&poll,json!({"yield_time_ms":5000}));
    let send=async{
        tokio::time::sleep(Duration::from_millis(100)).await;
        writer.call("managed_write_stdin",with(&poll,json!({"chars":"show\n","yield_time_ms":0}))).await
    };
    let (first,_)=tokio::join!(client.call("managed_write_stdin",wait),send);
    assert_eq!(first["wait_reason"],"output","{first}");
    assert!(first["poll_wall_time_seconds"].as_f64().unwrap()<4.0);
    // Either underlying pipe can wake the first request. Consume/retry stdout starting
    // from a known cursor; we prove data is not stolen between client pumps.
    let replay_request=with(&poll,json!({"yield_time_ms":2000,"output_window_bytes":7}));
    let deadline=tokio::time::Instant::now()+Duration::from_secs(8);
    let first_stdout=loop {
        let v=client.call("managed_write_stdin",replay_request.clone()).await;
        if v["output_delta"]["stdout"]["available_bytes"].as_u64().unwrap()>=11
            && v["output_delta"]["stderr"]["available_bytes"].as_u64().unwrap()>=2 {break v;}
        assert!(tokio::time::Instant::now()<deadline,"both fixture streams were not captured");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert_eq!(first_stdout["output_delta"]["stdout"]["data"],"first","{first_stdout}");
    assert_eq!(first_stdout["next_output_cursor"]["stdout"],5);
    assert!(first_stdout.get("stdout").is_none() && first_stdout.get("output").is_none());
    let replay=writer.call("managed_write_stdin",replay_request).await;
    assert_eq!(replay["output_delta"]["stdout"]["data"],"first","Retrying an uncommitted range must not consume output");
    let window=client.call("managed_write_stdin",with(&poll,json!({"output_cursor":{"stdout":5,"stderr":0},
        "output_window_bytes":32768,"yield_time_ms":150}))).await;
    assert_eq!(window["output_delta"]["stdout"]["data"],"|extra","{window}");
    let mut cursor=window["next_output_cursor"].clone();
    let binary=if window["output_delta"]["stderr"]["data"]!=""{window}else{
        let next=client.call("managed_write_stdin",with(&poll,json!({"output_cursor":cursor,"yield_time_ms":300}))).await;
        cursor=next["next_output_cursor"].clone();next
    };
    assert_eq!(binary["output_delta"]["stderr"]["encoding"],"base64","{binary}");
    assert_eq!(binary["output_delta"]["stderr"]["data"],"/0U=");
    let quiet=client.call("managed_write_stdin",with(&poll,json!({"output_cursor":cursor,"yield_time_ms":150}))).await;
    assert_eq!(quiet["wait_reason"],"deadline","{quiet}");
    assert_eq!(quiet["output_delta"]["stdout"]["data"],"","Previously committed output must not repeat");
    assert_eq!(quiet["next_output_cursor"],cursor);
    assert!(quiet["last_output_age_seconds"].as_f64().unwrap()>=0.10);
    // Sending input is a distinct effect. The terminal poll can still page the
    // saved original bytes even if another client observed its last chunk.
    writer.call("managed_write_stdin",with(&poll,json!({"output_cursor":cursor,"chars":"exit\n","yield_time_ms":0}))).await;
    let done=client.call("managed_write_stdin",with(&poll,json!({"output_cursor":cursor,"output_window_bytes":32768,
        "yield_time_ms":4000}))).await;
    let done=if done["finished"]==true {done}else{
        let stop=client.call("managed_write_stdin",with(&poll,json!({"output_cursor":done["next_output_cursor"],
            "yield_time_ms":4000}))).await;
        assert_eq!(done["output_delta"]["stdout"]["data"],"SECOND","{done}");stop
    };
    assert_eq!(done["execution_phase"],"terminal","{done}");
    assert_eq!(done["exit_code"],7,"{done}");
    let copy:Value=serde_json::from_str(&s.local_copy_tool_result(&chat,mid).unwrap()).unwrap();
    assert_eq!(copy["stdout"]["data"],"first|extraSECOND");
    assert_eq!(copy["stderr"]["data"],"/0U=");
    let again=writer.call("managed_write_stdin",with(&poll,json!({"output_cursor":zero,"output_window_bytes":32768}))).await;
    assert_eq!(again["output_delta"]["stdout"]["data"],"first|extraSECOND");
    assert_eq!(again["status"],"failed");
    let read_args=with(&base,json!({"operation_id":mid,"output_cursor":zero,"output_window_bytes":32768}));
    let recorded=client.call("managed_get_operation",read_args.clone()).await;
    assert_eq!(recorded["output_delta"]["stdout"]["data"],"first|extraSECOND");
    assert_eq!(recorded["output_delta"]["stderr"]["data"],"/0U=");
    assert_eq!(recorded["exit_code"],7);
    let same=writer.call("managed_get_operation",read_args).await;
    assert_eq!(same["output_delta"],recorded["output_delta"]);
    fs::write(root.join("long.py"),"import sys\nsys.stdout.buffer.write(b'x'*(3*1024*1024)+b'FINAL')\nsys.stdout.buffer.flush()\n").unwrap();
    let long=client.call("managed_exec_command",with(&base,json!({"cmd":"python -u long.py",
        "owner_message_id":signed,"yield_time_ms":5000,"max_output_tokens":16}))).await;
    assert_eq!(long["status"],"succeeded","{long}");
    let cap=crate::local_tool::MAX_STREAM_BYTES;
    let overflow=client.call("managed_write_stdin",with(&base,json!({"session_id":long["operation_id"],
        "chars":"","yield_time_ms":0,"output_cursor":{"stdout":cap,"stderr":0},"output_window_bytes":16}))).await;
    let page=&overflow["output_delta"]["stdout"];
    assert_eq!(page["limitation"],"output_overrun","{page}");
    assert!(page["dropped_bytes"].as_u64().unwrap()>0);
    assert_eq!(page["data"].as_str().unwrap().len(),16);
    let final_offset=page["observed_bytes"].as_u64().unwrap()-5;
    let tail=client.call("managed_write_stdin",with(&base,json!({"session_id":long["operation_id"],
        "chars":"","yield_time_ms":0,"output_cursor":{"stdout":final_offset,"stderr":0}}))).await;
    assert_eq!(tail["output_delta"]["stdout"]["data"],"FINAL");
    assert_eq!(tail["has_more_output"],false);
    let copy:Value=serde_json::from_str(&s.local_copy_tool_result(&chat,long["operation_id"].as_i64().unwrap()).unwrap()).unwrap();
    assert!(copy["stdout"]["omitted_bytes"].as_u64().unwrap()>0);
    assert!(copy["stdout"]["tail"]["data"].as_str().unwrap().ends_with("FINAL"));
    fs::remove_file(root.join("probe.py")).unwrap();
    fs::remove_file(root.join("long.py")).unwrap();
    fs::remove_dir(&root).unwrap();
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=6)]
async fn twenty_distinct_signed_workers_hold_real_parallel_shells_and_an_exclusive_waits() {
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-twenty-shells-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("hold.py"),"import sys\nprint('READY',flush=True)\nsys.stdin.readline()\nprint('DONE',flush=True)\n").unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url=format!("http://{}/mcp",listener.local_addr().unwrap());
    let server=tokio::spawn(super::super::super::serve(s.clone(),listener));
    let routes=(0..=20).map(|i|{
        let chat=s.create_pool_chat(&format!("Synthetic {i}"),false).unwrap();
        s.set_project_root(&chat,Some(&root)).unwrap();
        s.fixture_grant_managed_host(&chat,if i==20{"host"}else{"host_parallel"}).unwrap();
        // This fixture stands in for an independently enrolled agent; no actual model is started.
        let (agent_ref,secret)=s.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
        let runtime=s.connect_agent_identity(&agent_ref,&secret,None).unwrap();
        let run=runtime.run_id.clone();
        let assignment=s.assign_pool_runtime(&run,&chat).unwrap();
        let signed=s.send_user_composed_to(&chat,Some(&assignment.id),"signed benign process fixture",&[],None).unwrap();
        (json!({"run_id":run,"runtime_token":runtime.runtime_token,"assignment_id":assignment.id}),signed)
    }).collect::<Vec<_>>();
    let mut jobs=tokio::task::JoinSet::new();
    let start_process=|url:String,(base,signed):(Value,i64)|async move{
        let mut client=Client::connect(url).await;
        client.call("managed_read_inbox",base.clone()).await;
        client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
        let start=client.call("managed_exec_command",with(&base,json!({"cmd":"python -u hold.py","owner_message_id":signed,
            "pipe_input":true,"timeout_ms":60000,"yield_time_ms":0,"output_cursor":{"stdout":0,"stderr":0}}))).await;
        (client,base,start)
    };
    for pair in routes[..20].iter().cloned() {
        let begin=start_process(url.clone(),pair);
        jobs.spawn(async move{
            let (mut client,base,start)=begin.await;
            let mid=start["session_id"].as_i64().expect("process receipt");
            let poll=with(&base,json!({"session_id":mid,"chars":"","output_cursor":{"stdout":0,"stderr":0},"yield_time_ms":5000}));
            let ready=if start["output_delta"]["stdout"]["data"].as_str().is_some_and(|s|s.contains("READY")){start}else{
                client.call("managed_write_stdin",poll.clone()).await
            };
            assert_eq!(ready["execution_phase"],"running","{ready}");
            assert!(ready["output_delta"]["stdout"]["data"].as_str().unwrap().contains("READY"),"{ready}");
            (client,poll,ready["next_output_cursor"].clone())
        });
    }
    let mut living=Vec::new();
    while let Some(join)=jobs.join_next().await{living.push(join.unwrap());}
    assert_eq!(living.len(),20,"all 20 real processes reached their simultaneous wait barrier");
    let (mut owner,base,queued)=start_process(url.clone(),routes[20].clone()).await;
    assert_eq!(queued["status"],"queued","{queued}");
    assert_eq!(queued["queue_reason"],"conflicting_operation_active","{queued}");
    let before=std::time::Instant::now();
    let typed=owner.call("managed_read_file",with(&base,json!({"path":"hold.py"}))).await;
    assert_eq!(typed["status"],"succeeded","typed read does not wait behind shell effects: {typed}");
    assert!(typed["output"].to_string().contains("READY"));
    eprintln!("synthetic localhost: typed read with 20 live shells and one exclusive shell queued={} ms",before.elapsed().as_millis());

    let cancel=owner.call("managed_cancel_operation",with(&base,json!({"operation_id":queued["operation_id"]}))).await;
    assert_eq!(cancel["status"],"cancelled","{cancel}");
    let mut jobs=tokio::task::JoinSet::new();
    for (mut client,poll,cursor) in living{
        jobs.spawn(async move{
            let done=client.call("managed_write_stdin",with(&poll,json!({"chars":"release\n","output_cursor":cursor}))).await;
            assert!(done["output_delta"]["stdout"]["data"].as_str().unwrap().contains("DONE"),"{done}");
            if done["finished"]!=true{
                let final_state=client.call("managed_write_stdin",with(&poll,json!({"output_cursor":done["next_output_cursor"]}))).await;
                assert_eq!(final_state["exit_code"],0,"{final_state}");
            }else{assert_eq!(done["exit_code"],0,"{done}");}
        });
    }
    while let Some(join)=jobs.join_next().await{join.unwrap();}
    fs::remove_file(root.join("hold.py")).unwrap();
    fs::remove_dir(&root).unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn coding_javascript_real_worker() {
    let (s, mut client, base, chat, server) = coding_fixture().await;
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&root).unwrap();
    fs::write(root.join("a"), "first").unwrap();
    fs::write(root.join("b"), "second").unwrap();
    s.set_project_root(&chat, Some(&root)).unwrap();
    let js = r#"
    const pair = await Promise.all(['a','b'].map(path=>tools.read_file({path})));
    const value=pair.map(x=>x.output).join('/');
    store("combined",value);
    text(value);
    await yield_control();
    await sleep(650);
    return typeof process + '/' + typeof require;
    "#;
    let req = with(&base, json!({"request_id":"read-two","code":js}));
    let start = client.call("managed_exec", req.clone()).await;
    assert_eq!(start["output"][0], "first/second", "{start}");
    assert_eq!(start["operation_ids"].as_array().unwrap().len(), 2);
    let cell_message=start["operation_id"].as_i64().unwrap();
    let history=s.history(&chat).unwrap();
    let row=|id:i64|serde_json::from_str::<crate::local_tool::Call>(
       &history.iter().find(|m|m.id==id).unwrap().text).unwrap();
    let parent=row(cell_message);
    assert_eq!(parent.status,"running","actual node not yet done");
    assert!(parent.stdout.contains("first/second"));
    assert!(matches!(parent.operation,crate::local_tool::Operation::CodeMode{..}));
    for id in start["operation_ids"].as_array().unwrap(){
        let child=row(id.as_i64().unwrap());
        assert_eq!(child.trace.unwrap().parent_message_id,cell_message);
        assert!(child.exit_code.is_some(),"historical file success marker");
        assert_eq!(child.status,"succeeded");
    }
    let mut next;
    let finalize=tokio::time::Instant::now();
    loop {
        next=client.call("managed_wait",with(&base,json!({"cell_id":start["cell_id"],"cursor":1}))).await;
        if next["status"]!="running" {break;}
        assert!(finalize.elapsed()<Duration::from_secs(3));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(next["status"], "completed", "{next}");
    assert_eq!(next["output"][0], "undefined/undefined");
    let history=s.history(&chat).unwrap();
    let parent:crate::local_tool::Call=serde_json::from_str(&history.iter().find(|m|m.id==cell_message).unwrap().text).unwrap();
    assert_eq!(parent.status,"succeeded");
    assert!(parent.stdout.contains("undefined/undefined"));
    let retry = client.call("managed_exec", req).await;
    assert_eq!(start["cell_id"], retry["cell_id"]);
    let memory = client
        .call(
            "managed_exec",
            with(&base, json!({"code":"return load('combined')"})),
        )
        .await;
    assert_eq!(memory["output"][0], "first/second");
    let blocked = client
        .call(
            "managed_exec",
            with(
                &base,
                json!({"code":"return await tools.managed_report_signature_check({message_id:1,expected_revision:1,signature_state:'verified'})"}),
            ),
        )
        .await;
    assert_eq!(blocked["status"], "failed");
    let spinning = client
        .call(
            "managed_exec",
            with(&base, json!({"code":"while(true){}","yield_time_ms":60})),
        )
        .await;
    let killed = client
        .call(
            "managed_wait",
            with(
                &base,
                json!({"cell_id":spinning["cell_id"],"terminate":true}),
            ),
        )
        .await;
    assert_eq!(killed["status"], "terminated", "{killed}");
    s.fixture_grant_managed_host(&chat,"host").unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let aid=base["assignment_id"].as_str().unwrap();
    let signed=s.send_user_composed_to(&chat,Some(aid),"signed code fixture",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    s.ack_managed_message(base["run_id"].as_str().unwrap(),base["runtime_token"].as_str().unwrap(),aid,signed).unwrap();
    let cmd = if cfg!(windows) {
        "Write-Output 'hello'"
    } else {
        "echo hello"
    };
    let shell=client.call("managed_exec",with(&base,json!({"code":format!("return (await tools.exec_command({{cmd:\"{cmd}\",owner_message_id:{signed}}})).output.trim()")}))).await;
    assert_eq!(shell["output"][0], "hello", "{shell}");
    let change = with(
        &base,
        json!({"code":r#"const first=await tools.read_file({path:'b'}); text(first.output); await yield_control(); await sleep(1000); await tools.apply_patch({owner_message_id:1,patch:"*** Begin Patch\n*** Delete File: b\n*** End Patch"});"#}),
    );
    let receipt = client.call("managed_exec", change).await;
    assert_eq!(receipt["status"], "running", "{receipt}");
    assert_eq!(receipt["operation_ids"].as_array().unwrap().len(), 1);
    let aid = base["assignment_id"].as_str().unwrap();
    let mid = s
        .send_user_composed_to(&chat, Some(aid), "change request", &[], None)
        .unwrap();
    let wait = with(&base, json!({"cell_id":receipt["cell_id"]}));
    let result = client.call("managed_wait", wait.clone()).await;
    assert_eq!(result["steering"]["pending_message_id"], mid);
    client.call("managed_read_inbox", base.clone()).await;
    s.ack_managed_message(
        base["run_id"].as_str().unwrap(),
        base["runtime_token"].as_str().unwrap(),
        aid,
        mid,
    )
    .unwrap();
    let stopped = client.call("managed_wait", wait).await;
    assert_eq!(stopped["status"], "interrupted", "{stopped}");
    assert!(root.join("b").exists());
    server.abort();
    for file in ["a", "b"] {
        fs::remove_file(root.join(file)).unwrap()
    }
    fs::remove_dir(root).unwrap()
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn coding_two_waiters_and_inbox_receive_the_same_steer_without_replay(){
    let (s,mut owner,base,chat,server)=coding_fixture().await;
    let root=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&root).unwrap();
    fs::write(root.join("x"),"fixture").unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    let aid=base["assignment_id"].as_str().unwrap();
    let script=r#"const r=await tools.read_file({path:'x'}); text(r.output);
await yield_control(); await sleep(20000); return 'old task must not finish';"#;
    let a=owner.call("managed_exec",with(&base,json!({"code":script,"request_id":"parallel-a"}))).await;
    let b=owner.call("managed_exec",with(&base,json!({"code":script,"request_id":"parallel-b"}))).await;
    assert_ne!(a["operation_id"],b["operation_id"]);
    assert_eq!(a["output"][0],"fixture");
    assert_eq!(b["output"][0],"fixture");
    let mut client_a=Client::connect(owner.url.clone()).await;
    let mut client_b=Client::connect(owner.url.clone()).await;
    let mut inbox=Client::connect(owner.url.clone()).await;
    let wait_a=with(&base,json!({"cell_id":a["cell_id"],"cursor":1,"yield_time_ms":7000}));
    let wait_b=with(&base,json!({"cell_id":b["cell_id"],"cursor":1,"yield_time_ms":7000}));
    let inbox_args=with(&base,json!({"wait_ms":7000}));
    let start=tokio::time::Instant::now();
    let send=async{
        tokio::time::sleep(Duration::from_millis(120)).await;
        let mid=s.send_user_composed_to(&chat,Some(aid),"replace both earlier instructions",&[],None).unwrap();
        (mid,tokio::time::Instant::now())
    };
    let (a_wake,b_wake,message,(mid,commit_returned))=tokio::join!(
        client_a.call("managed_wait",wait_a.clone()),client_b.call("managed_wait",wait_b.clone()),
        inbox.call("managed_read_inbox",inbox_args),send);
    assert!(start.elapsed()<Duration::from_secs(3),"wait was not event-driven");
    for w in [a_wake,b_wake] {assert_eq!(w["steering"]["pending_message_id"],mid,"{w}");}
    assert_eq!(message["messages"][0]["id"],mid);
    let wake_returned=tokio::time::Instant::now();
    let ack=inbox.accept_fixture(with(&base,json!({"message_id":mid}))).await;
    assert_eq!(ack["acknowledged"],true);
    eprintln!("isolated local_http steering_commit_return_to_three_results_us={} steering_ack_http_us={}",
        (wake_returned-commit_returned).as_micros(),wake_returned.elapsed().as_micros());
    for req in [wait_a,wait_b]{
        let settled=owner.call("managed_wait",req).await;
        assert_eq!(settled["status"],"interrupted","{settled}");
        assert_eq!(settled["output"],json!([]));
    }
    let history=s.history(&chat).unwrap();
    for id in [a["operation_id"].as_i64().unwrap(),b["operation_id"].as_i64().unwrap()]{
        let cell:crate::local_tool::Call=serde_json::from_str(&history.iter().find(|m|m.id==id).unwrap().text).unwrap();
        assert_eq!(cell.status,"interrupted");
    }
    assert_eq!(fs::read(root.join("x")).unwrap(),b"fixture");
    fs::remove_file(root.join("x")).unwrap();
    fs::remove_dir(root).unwrap();
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn coding_nested_read_signed_patch_and_actual_failed_cargo_build(){
    let (s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let fixture=format!("tool-observe-cargo-{}",uuid::Uuid::new_v4());
    let root=target.join(&fixture);
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("Cargo.toml"),b"[package]\nname=\"tool_observe_fixture\"\nversion=\"0.1.0\"\nedition=\"2021\"\n\n[workspace]\n").unwrap();
    fs::write(root.join("Cargo.lock"),b"version = 4\n\n[[package]]\nname = \"tool_observe_fixture\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(root.join("src/main.rs"),b"fn main() { let _n = 1; }\n").unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    s.fixture_grant_managed_host(&chat,"host").unwrap(); // local fixture-only opt-in
    s.authorize_synthetic_owner_for_acceptance();
    let aid=base["assignment_id"].as_str().unwrap();
    let mid=s.send_user_composed_to(&chat,Some(aid),"debug fixture only",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    s.ack_managed_message(base["run_id"].as_str().unwrap(),base["runtime_token"].as_str().unwrap(),aid,mid).unwrap();
    let patch="*** Begin Patch\n*** Update File: src/main.rs\n@@\n-fn main() { let _n = 1; }\n+fn main() { let _n = missing_fixture_name; }\n*** End Patch";
    let code=format!(r#"const before=await tools.read_file({{path:"src/main.rs"}});
const patch=await tools.apply_patch({{patch:{},owner_message_id:{}}});
let build=await tools.exec_command({{cmd:"cargo build --offline --locked --quiet --message-format=json",owner_message_id:{},yield_time_ms:250,timeout_ms:20000}});
while(!build.finished&&!build.steering){{
  build=await tools.write_stdin({{session_id:build.session_id,chars:"",yield_time_ms:1000}});
}}
return {{before:before.status,patch:patch.status,exit:build.exit_code,kind:build.error?.code,
 diagnostics:build.diagnostics,stderr:build.output,build_receipt:build.operation_id}};"#,json!(patch),mid,mid);
    let mut result=client.call("managed_exec",with(&base,json!({"code":code,"yield_time_ms":5000}))).await;
    let cell=result["cell_id"].clone();
    let started=tokio::time::Instant::now();
    if result["status"]=="running" {
        while result["status"]=="running" {
            result=client.call("managed_wait",with(&base,json!({"cell_id":cell,"cursor":0,"yield_time_ms":4000}))).await;
            assert!(started.elapsed()<Duration::from_secs(30));
        }
    }
    assert_eq!(result["status"],"completed","{result}");
    let out:Value=serde_json::from_str(result["output"][0].as_str().unwrap()).unwrap();
    assert_eq!(out["before"],"succeeded","{out}");
    assert_eq!(out["patch"],"succeeded","{out}");
    assert_eq!(out["exit"],101,"{out}");
    assert_eq!(out["kind"],"process_exit");
    let errors=out["diagnostics"].as_array().unwrap();
    let error=errors.iter().find(|e|e["code"]=="E0425").unwrap_or_else(||panic!("missing synthetic E0425: {out}"));
    assert_eq!(error["level"],"error");
    assert_eq!(error["line"],1);
    assert!(error["column"].as_u64().unwrap()>1);
    assert!(error["file"].as_str().unwrap().replace('\\',"/").ends_with("src/main.rs"));
    assert!(error["message"].as_str().unwrap().contains("missing_fixture_name"));
    let history=s.history(&chat).unwrap();
    let id=out["build_receipt"].as_i64().unwrap();
    let build:crate::local_tool::Call=serde_json::from_str(&history.iter().find(|r|r.id==id).unwrap().text).unwrap();
    assert_eq!(build.process_exit_code(),Some(101));
    let problem=build.diagnostics.iter().find(|d|d.code.as_deref()==Some("E0425")).unwrap();
    let shown=crate::compiler_diagnostics::preview(&root,&root,problem).unwrap();
    assert_eq!(shown.name,"src/main.rs");
    assert!(shown.text.iter().any(|(line,text)|*line==1&&text.contains("missing_fixture_name")));
    assert!(!build.stdout.is_empty(),"raw machine JSON is retained");
    assert_eq!(build.trace.unwrap().parent_message_id,result["operation_id"].as_i64().unwrap());
    assert_eq!(crate::project_context::canonical_directory(&root).unwrap(),root);
    assert_eq!(root.parent(),Some(target.as_path()));
    fs::remove_dir_all(&root).unwrap();
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn task_plan_http_is_chat_scoped_validated_and_revisioned(){
    let (s,mut client,base,chat,server)=coding_fixture().await;
    assert_eq!(client.call("managed_get_plan",base.clone()).await["revision"],0);
    let steps=json!([{"step":"Inspect source","description":"Compare the expected and observed behavior.","status":"in_progress"},{"step":"Verify result","status":"pending"}]);
    let update=with(&base,json!({"expected_revision":0,"request_id":"initial","plan":steps,"explanation":"Fixture goal","work_context":"Fixture checkout examined"}));
    let refused=client.rpc("tools/call",json!({"name":"managed_update_plan","arguments":update}),false).await;
    assert_eq!(refused["isError"],true,"A launch alone is not a task");
    let aid=base["assignment_id"].as_str().unwrap();
    let msg=s.send_user_composed_to(&chat,Some(aid),"plan fixture",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    client.accept_fixture(with(&base,json!({"message_id":msg}))).await;
    let retired=client.rpc("tools/call",json!({"name":"managed_update_plan","arguments":with(&base,json!({"expected_revision":0,"request_id":"old","steps":steps}))}),false).await;
    assert_eq!(retired["isError"],true,"the retired steps spelling must not be accepted");
    let initial=client.call("managed_update_plan",update.clone()).await;
    assert_eq!(initial["revision"],1);
    assert_eq!(initial["steps"][0]["description"],"Compare the expected and observed behavior.");
    assert_eq!(initial,client.call("managed_update_plan",update).await);
    let invalid=client.rpc("tools/call",json!({"name":"managed_update_plan","arguments":with(&base,json!({
        "expected_revision":1,"request_id":"invalid","plan":[{"step":"One","status":"in_progress"},{"step":"Two","status":"in_progress"}]}))}),false).await;
    assert_eq!(invalid["isError"],true);
    let alien=client.rpc("tools/call",json!({"name":"managed_get_plan","arguments":with(&base,json!({"assignment_id":uuid::Uuid::new_v4().to_string()}))}),false).await;
    assert_eq!(alien["isError"],true);
    let mut other=Client::connect(client.url.clone()).await;
    let next=|key:&str|with(&base,json!({"expected_revision":1,"request_id":key,"plan":[{"step":key,"status":"completed"}],"verification_note":"One test passed"}));
    let attempt=|parameters:Value|json!({"name":"managed_update_plan","arguments":parameters});
    let (a,b)=tokio::join!(client.rpc("tools/call",attempt(next("A")),false),
        other.rpc("tools/call",attempt(next("B")),false));
    assert_ne!(a.get("isError").and_then(Value::as_bool).unwrap_or(false),b.get("isError").and_then(Value::as_bool).unwrap_or(false));
    assert_eq!(client.call("managed_get_plan",base.clone()).await["revision"],2);
    let saved=s.local_plan(&chat).unwrap();
    assert_eq!(saved.revision,2);
    assert_eq!(saved.work_context.as_deref(),Some("Fixture checkout examined"));
    assert_eq!(saved.verification_note.as_deref(),Some("One test passed"));
    assert_eq!(initial["owner_message_id"],msg);
    assert_eq!(initial["task_state"],"active");
    let follow=s.send_user_composed_to(&chat,Some(aid),"Change the fixture plan.",&[],None).unwrap();
    assert_eq!(client.call("managed_get_plan",base.clone()).await["task_state"],"newer_instruction");
    let alias_plan=with(&base,json!({"expected_revision":2,"request_id":"codex-shape","plan":steps,"owner_message_id":follow,
        "explanation":null}));
    let steering=client.rpc("tools/call",attempt(alias_plan.clone()),false).await;
    assert_eq!(steering["isError"],true,"{steering}");
    client.call("managed_read_inbox",base.clone()).await;
    client.accept_fixture(with(&base,json!({"message_id":follow}))).await;
    let stale=client.rpc("tools/call",attempt(with(&alias_plan,json!({"owner_message_id":msg}))),false).await;
    assert_eq!(stale["isError"],true,"{stale}");
    let alias=client.call("managed_update_plan",alias_plan).await;
    assert_eq!(alias["revision"],3);
    assert_eq!(alias["owner_message_id"],follow);
    assert_eq!(alias["task_state"],"active");
    assert!(alias["verification_note"].is_null(),"A report for the old owner message is not verification of the new revision");
    let finish=client.call("managed_send_message",with(&base,json!({"request_id":uuid::Uuid::new_v4().to_string(),"kind":"final","text":"Fixture completed.","finish_through_message_id":follow}))).await;
    assert_eq!(finish["finished_through_message_id"],follow,"{finish}");
    let final_plan=s.local_plan(&chat).unwrap();
    assert_eq!(final_plan.task_state,Some(crate::task_plan::TaskState::Finished));
    assert_eq!(final_plan.steps[0].status,crate::task_plan::Status::InProgress,
        "finishing conversation does not invent step completion");
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn task_plan_cancel_is_revision_fenced_and_requires_new_owner_instruction(){
    let (s,mut client,base,chat,server)=coding_fixture().await;
    let aid=base["assignment_id"].as_str().unwrap();
    let msg=s.send_user_composed_to(&chat,Some(aid),"First task",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    client.accept_fixture(with(&base,json!({"message_id":msg}))).await;
    let args=|key,revision|with(&base,json!({"request_id":key,"expected_revision":revision,
        "plan":[{"step":"Fixture check","status":"in_progress"}],"verification_note":"Durable evidence"}));
    let before=client.call("managed_update_plan",args("first",0)).await;
    assert_eq!(before["revision"],1);
    let cancel=s.cancel_local_plan(&chat,1).unwrap();
    assert_eq!(cancel.revision,2);
    assert!(s.cancel_local_plan(&chat,1).is_err());
    let after=client.call("managed_get_plan",base.clone()).await;
    assert_eq!(after["task_state"],"cancelled");
    assert_eq!(after["verification_note"],"Durable evidence");
    for update in [args("first",0),args("retry",2)]{
        let refused=client.rpc("tools/call",json!({"name":"managed_update_plan","arguments":update}),false).await;
        assert_eq!(refused["isError"],true,"cancelled plan cannot be revived by old assignment messages");
    }
    let next=s.send_user_composed_to(&chat,Some(aid),"New task",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    client.accept_fixture(with(&base,json!({"message_id":next}))).await;
    let opened=client.call("managed_update_plan",args("new",2)).await;
    assert_eq!(opened["revision"],3);
    assert_eq!(opened["owner_message_id"],next);
    assert_eq!(opened["task_state"],"active");
    assert!(opened["cancelled_at"].is_null());
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn running_cell_cancel_uses_exact_managed_operation_receipt(){
    let (s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-cell-stop-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();s.set_project_root(&chat,Some(&root)).unwrap();
    let cell=client.call("managed_exec",with(&base,json!({"code":"await sleep(20000);return 'late';","yield_time_ms":20}))).await;
    let mid=cell["operation_id"].as_i64().unwrap();
    let alien=client.rpc("tools/call",json!({"name":"managed_cancel_operation","arguments":
        with(&base,json!({"assignment_id":uuid::Uuid::new_v4().to_string(),"operation_id":mid}))}),false).await;
    assert_eq!(alien["isError"],true);
    let stop=client.call("managed_cancel_operation",with(&base,json!({"operation_id":mid}))).await;
    assert_eq!(stop["cancel_requested"],true,"{stop}");
    assert_eq!(stop["effects_rolled_back"],false);
    let out=client.call("managed_wait",with(&base,json!({"cell_id":cell["cell_id"],"yield_time_ms":3000}))).await;
    assert_eq!(out["status"],"terminated","{out}");
    let status=client.call("managed_cancel_operation",with(&base,json!({"operation_id":mid}))).await;
    assert_eq!(status["status"],"cancelled","{status}");
    assert_eq!(status["settled"],true);
    fs::remove_dir(&root).unwrap();
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
#[cfg(windows)]
async fn windows_conpty_has_console_input_resize_exit_and_confirmed_job_tree_cancel(){
    let (s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-conpty-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    s.fixture_grant_managed_host(&chat,"host").unwrap(); // Synthetic local owner only.
    let aid=base["assignment_id"].as_str().unwrap();
    let unsigned=s.send_user_composed_to(&chat,Some(aid),"unsigned terminal fixture",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    client.accept_fixture(with(&base,json!({"message_id":unsigned}))).await;
    let unsigned_host=client.rpc("tools/call",json!({"name":"managed_exec_command","arguments":
        with(&base,json!({"cmd":"echo neither host nor PTY may start","owner_message_id":unsigned,"tty":true}))}),false).await;
    assert_eq!(unsigned_host["isError"],true,"A host grant alone is not a signed owner task");
    s.authorize_synthetic_owner_for_acceptance();
    let signed=s.send_user_composed_to(&chat,Some(aid),"signed terminal fixture",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
    let timed=r#"import sys,os
print("INITIAL",sys.stdin.isatty(),sys.stdout.isatty(),sys.stderr.isatty(),os.get_terminal_size().columns,flush=True)
val=input()
print("RECEIVED="+val+" WIDTH="+str(os.get_terminal_size().columns),flush=True)
print("SEPARATE-STREAM-MARKER",file=sys.stderr,flush=True)
sys.exit(7)
"#;
    fs::write(root.join("terminal_fixture.py"),timed).unwrap();
    let start=client.call("managed_exec_command",with(&base,json!({"cmd":"python -u terminal_fixture.py","owner_message_id":signed,"tty":true,"cols":92,"rows":30,"yield_time_ms":30}))).await;
    let sid=start["session_id"].as_i64().unwrap_or_else(||panic!("{start}"));
    assert_eq!(start["output_mode"],"terminal_combined");
    let snapshot=with(&base,json!({"session_id":sid,"chars":"","yield_time_ms":120}));
    let ready_at=tokio::time::Instant::now();
    loop {
        let v=client.call("managed_write_stdin",snapshot.clone()).await;
        if crate::local_tool::vt_preview(v["output"].as_str().unwrap_or("")).contains("INITIAL True True True 92"){break;}
        assert!(v["finished"]!=true&&ready_at.elapsed()<Duration::from_secs(8),"{v}");
    }
    let resize=client.call("managed_resize_terminal",with(&base,json!({"session_id":sid,"cols":106,"rows":36}))).await;
    assert_eq!(resize["resized"],true,"{resize}");
    let done=client.call("managed_write_stdin",with(&base,json!({"session_id":sid,"chars":"fixture-line\r","yield_time_ms":3000}))).await;
    assert_eq!(done["exit_code"],7,"{done}");
    let raw=done["output"].as_str().unwrap();
    assert!(raw.contains('\u{1b}'),"actual VT capture was lost");
    let stdout=crate::local_tool::vt_preview(raw);
    assert!(stdout.contains("RECEIVED=fixture-line WIDTH=106"),"{done}");
    assert!(stdout.contains("SEPARATE-STREAM-MARKER"));
    assert!(done.get("stderr").is_none());
    let subtree=r#"import subprocess,sys,time
p=subprocess.Popen([sys.executable,"-c","import pathlib,time;time.sleep(2.6);pathlib.Path('unexpected.txt').write_text('escaped')"])
print("SUBTREE_READY",p.pid,flush=True)
time.sleep(20)
"#;
    fs::write(root.join("tree_fixture.py"),subtree).unwrap();
    for tty in [true,false] {
    let job=client.call("managed_exec_command",with(&base,json!({"cmd":"python -u tree_fixture.py","owner_message_id":signed,"tty":tty,"yield_time_ms":30}))).await;
    assert_eq!(job["output_mode"],if tty{"terminal_combined"}else{"separate_pipes"},"{job}");
    let job_id=job["session_id"].as_i64().unwrap_or_else(||panic!("{job}"));
    let poll=with(&base,json!({"session_id":job_id,"chars":"","yield_time_ms":100}));
    let ready_at=tokio::time::Instant::now();
    loop {
        let v=client.call("managed_write_stdin",poll.clone()).await;
        if v["output"].as_str().unwrap_or("").contains("SUBTREE_READY"){break;}
        assert!(v["finished"]!=true&&ready_at.elapsed()<Duration::from_secs(8),"{v}");
    }
    let refused=client.rpc("tools/call",json!({"name":"managed_cancel_operation","arguments":
        with(&base,json!({"assignment_id":uuid::Uuid::new_v4().to_string(),"operation_id":job_id}))}),false).await;
    assert_eq!(refused["isError"],true);
    let queued=client.call("managed_exec_command",with(&base,json!({"cmd":"Write-Output 'must not run'","owner_message_id":signed,"yield_time_ms":0}))).await;
    assert_eq!(queued["status"],"queued","{queued}");
    let removed=client.call("managed_cancel_operation",with(&base,json!({"operation_id":queued["operation_id"]}))).await;
    assert_eq!(removed["status"],"cancelled","{removed}");
    assert_eq!(removed["settled"],true);
    let stop=client.call("managed_cancel_operation",with(&base,json!({"operation_id":job_id}))).await;
    assert_eq!(stop["cancel_requested"],true);
    let outcome=client.call("managed_write_stdin",with(&poll,json!({"yield_time_ms":4000}))).await;
    assert_eq!(outcome["status"],"cancelled","{outcome}");
    assert_eq!(outcome["error"]["code"],"cancelled");
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!root.join("unexpected.txt").exists(),"descendant survived private Job termination (tty={tty})");
    }
    fs::remove_file(root.join("terminal_fixture.py")).unwrap();
    fs::remove_file(root.join("tree_fixture.py")).unwrap();
    fs::remove_dir(&root).unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[cfg(windows)]
#[ignore = "uses the installed Codex app-server with an isolated home, Python test MCP server and Node"]
async fn coding_bridge_real_app_server() {
    let (s, mut client, base, chat, server) = coding_fixture().await;
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let home = root.join("codex");
    let cwd = root.join("work");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&cwd).unwrap();
    s.set_project_root(&chat, Some(&cwd)).unwrap();
    s.fixture_grant_managed_host(&chat,"host").unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let aid=base["assignment_id"].as_str().unwrap();
    let signed=s.send_user_composed_to(&chat,Some(aid),"signed external fixture",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
    let python = std::process::Command::new("python")
        .args(["-c", "import sys;print(sys.executable)"])
        .output()
        .unwrap();
    let program = String::from_utf8(python.stdout).unwrap();
    let py = r#"import sys,json
for line in sys.stdin:
 d=json.loads(line)
 if 'id' not in d: continue
 m=d['method']
 result={'initialize':{'protocolVersion':d['params'].get('protocolVersion'),'serverInfo':{'name':'fake','version':'1'},'capabilities':{'tools':{},'resources':{}}},'tools/list':{'tools':[{'name':'echo','description':'fixture echo','inputSchema':{'type':'object'}}]},'tools/call':{'content':[{'type':'text','text':d.get('params',{}).get('arguments',{}).get('word','empty')}]},'resources/list':{'resources':[{'name':'note','uri':'test://note'}]},'resources/templates/list':{'resourceTemplates':[{'name':'sample','uriTemplate':'test://{name}'}]},'resources/read':{'contents':[{'uri':'test://note','text':'yes'}]}}.get(m,{})
 print(json.dumps({'jsonrpc':'2.0','id':d['id'],'result':result}),flush=True)"#;
    fs::write(
        home.join("config.toml"),
        format!(
            "[mcp_servers.fixture]\ncommand={}\nargs={}\n",
            json!(program.trim()),
            json!(["-u", "-c", py])
        ),
    )
    .unwrap();
    s.fixture_bridge_home(home);
    for (name, extra) in [
        ("managed_list_mcp_servers", json!({})),
        ("managed_list_mcp_tools", json!({"server":"fixture"})),
        ("managed_list_mcp_resources", json!({"server":"fixture"})),
        (
            "managed_list_mcp_resource_templates",
            json!({"server":"fixture"}),
        ),
        (
            "managed_tool_search",
            json!({"query":"echo","server":"fixture"}),
        ),
    ] {
        let r = client.call(name, with(&base, extra)).await;
        assert_eq!(r["mcp"]["items"][0]["server"], "fixture", "{name}: {r}");
    }
    let resource = client
        .call(
            "managed_read_mcp_resource",
            with(&base, json!({"server":"fixture","uri":"test://note"})),
        )
        .await;
    assert_eq!(resource["mcp"]["contents"][0]["text"], "yes", "{resource}");
    let js = r#"const q=await tools.tool_search({query:"echo",server:"fixture"});
    const t=q.mcp.items[0];
    const r=await tools.call_mcp_tool({server:t.server,tool:t.tool,owner_message_id:OWNER,arguments:{word:"through-js"}});
    return r.mcp.content[0].text;"#;
    let reply = client
        .call("managed_exec", with(&base, json!({"code":js.replace("OWNER",&signed.to_string())})))
        .await;
    assert_eq!(reply["output"][0], "through-js", "{reply}");
    let refusal=client.rpc("tools/call",json!({"name":"managed_call_mcp_tool","arguments":with(&base,json!({"server":"agent_chat","tool":"managed_status","owner_message_id":signed}))}),false).await;
    assert_eq!(refusal["isError"], true);
    s.begin_app_shutdown();
    server.abort();
    drop(s);
    for _ in 0..50 {
        if fs::remove_dir_all(&root).is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await
    }
    panic!("Temporary directory not released")
}


#[tokio::test(flavor="multi_thread",worker_threads=4)]
#[cfg(windows)]
async fn long_multiline_shell_runs_via_managed_mcp_and_reports_real_windows_limit(){
    let (s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-long-command-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    s.fixture_grant_managed_host(&chat,"host").unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let aid=base["assignment_id"].as_str().unwrap();
    let signed=s.send_user_composed_to(&chat,Some(aid),"signed multiline tool fixture",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
    let cmd=format!("{}[Console]::Write('LONG_SCRIPT_END')\n",format!("# {}\n","\u{0416}".repeat(64)).repeat(100));
    assert!(cmd.len()>8192&&cmd.lines().count()>80);
    for tty in [false,true] {
        let r=client.call("managed_exec_command",with(&base,json!({"cmd":cmd,"owner_message_id":signed,"tty":tty,"yield_time_ms":5000}))).await;
        assert_eq!(r["exit_code"],0,"{r}");
        let out=r["output"].as_str().unwrap();
        assert_eq!(crate::local_tool::vt_preview(out).trim(),"LONG_SCRIPT_END","{r}");
    }
    let too_large=format!("# {}\n[Console]::Write('MUST_NOT_RUN')","x".repeat(33_000));
    let r=client.call("managed_exec_command",with(&base,json!({"cmd":too_large,"owner_message_id":signed,"yield_time_ms":5000}))).await;
    assert_eq!(r["status"],"failed","{r}");
    assert!(r["error"]["message"].as_str().unwrap().contains("32,767 UTF-16"),"{r}");
    assert!(r["exit_code"].is_null()&&r["output"]=="","{r}");
    fs::remove_dir(&root).unwrap();
    server.abort();
}


#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn compact_shell_bounds_one_body_without_losing_noisy_unicode_streams() {
    use base64::Engine;
    let (s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-compact-output-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("many.py"),"import sys\nsys.stdout.buffer.write(bytes.fromhex('e29883')*24001)\nsys.stderr.buffer.write(bytes.fromhex('f09f9a80')*18001)\n").unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    s.fixture_grant_managed_host(&chat,"host").unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let aid=base["assignment_id"].as_str().unwrap();
    let signed=s.send_user_composed_to(&chat,Some(aid),"signed compact output fixture",&[],None).unwrap();
    client.call("managed_read_inbox",base.clone()).await;
    client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
    let live=with(&base,json!({"cmd":"python many.py","owner_message_id":signed,"yield_time_ms":5000}));
    let wire=client.rpc("tools/call",json!({"name":"managed_exec_command","arguments":live}),false).await;
    assert_eq!(wire["content"],json!([]));
    let preview=&wire["structuredContent"];
    assert_eq!(preview["status"],"succeeded","{:?}",preview["error"]);
    assert_eq!(preview["output_budget"]["max_output_tokens"],10000);
    assert_eq!(preview["output_budget"]["max_raw_bytes"],32768);
    assert!(preview["output"].as_str().unwrap().len()<=32768);
    assert_eq!(preview["truncated"],true);
    assert!(preview.get("stdout").is_none() && preview.get("stderr").is_none());
    let prefix=with(&base,json!({"session_id":preview["operation_id"],"chars":"","yield_time_ms":0}));
    let request=|cursor:&Value,max:u64|with(&prefix,json!({"output_cursor":cursor,"max_output_tokens":max,"output_window_bytes":32768}));
    let zero=json!({"stdout":0,"stderr":0});
    let small=client.call("managed_write_stdin",request(&zero,11)).await;
    let again=client.call("managed_write_stdin",request(&zero,11)).await;
    assert_eq!(small["output_delta"],again["output_delta"]);
    assert_eq!(small["output_budget"]["max_raw_bytes"],44);
    assert!(small["next_output_cursor"]["stdout"].as_u64().unwrap()>0);
    assert!(small["next_output_cursor"]["stderr"].as_u64().unwrap()>0);
    assert!(small.get("stdout").is_none()&&small.get("stderr").is_none()&&small.get("output").is_none());
    let mut cursor=zero;
    let mut captured=[vec![],vec![]];
    let mut done=false;
    for _ in 0..64 {
        let v=client.call("managed_write_stdin",request(&cursor,1024)).await;
        let mut bytes=0;
        for (i,key) in ["stdout","stderr"].into_iter().enumerate(){
            let stream=&v["output_delta"][key];
            let data=stream["data"].as_str().unwrap();
            let raw=if stream["encoding"]=="utf8"{data.as_bytes().to_vec()}
                else{base64::engine::general_purpose::STANDARD.decode(data).unwrap()};
            bytes+=raw.len();
            captured[i].extend(raw);
        }
        assert!(bytes<=4096);
        if v["has_more_output"]==false{done=true;break;}
        assert_ne!(cursor,v["next_output_cursor"]);
        cursor=v["next_output_cursor"].clone();
    }
    assert!(done);
    assert_eq!(captured[0],"\u{2603}".repeat(24001).into_bytes());
    assert_eq!(captured[1],"\u{1f680}".repeat(18001).into_bytes());
    let tools=client.rpc("tools/list",json!({}),false).await;
    let catalog=tools["tools"].as_array().expect("MCP tools/list");
    for name in ["managed_exec_command","managed_write_stdin"] {
        let tool=catalog.iter().find(|t|t["name"]==name).expect("shell tool in catalog");
        assert!(tool["inputSchema"]["properties"].get("output_format").is_none());
    }
    for format in ["legacy","compact"] {
        let retired=client.rpc("tools/call",json!({"name":"managed_write_stdin","arguments":
            with(&request(&json!({"stdout":0,"stderr":0}),11),json!({"output_format":format}))}),false).await;
        assert_eq!(retired["isError"],true,"{retired}");
    }
    fs::remove_file(root.join("many.py")).unwrap();
    fs::remove_dir(&root).unwrap();
    server.abort();
}
