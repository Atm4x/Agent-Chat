// Shared test input setup: operation and input session use the same receipt
// number, but observation has its own public schema.
fn observation_args(mut args: Value) -> Value {
    let fields=args.as_object_mut().expect("fixture arguments");
    let session=fields.remove("session_id").expect("fixture session receipt");
    assert_eq!(fields.remove("chars"),Some(json!("")));
    fields.insert("operation_id".into(),session);
    args
}

use super::*;
use std::fs;

fn with(base:&Value,extras:Value)->Value {
    let mut args=base.clone();
    let fields=args.as_object_mut().expect("fixture arguments");
    for key in ["run_id","runtime_token","assignment_id"] { fields.remove(key); }
    fields.extend(extras.as_object().unwrap().clone());
    args
}
mod windows_runtime_tests { include!("windows_runtime_tests.rs"); }

async fn coding_fixture() -> (
    Store,
    Client,
    Value,
    String,
    tokio::task::JoinHandle<impl Send>,
) {
    let s = Store::open_with_desktop(Path::new(":memory:"), true).unwrap();
    let chat = s.create_pool_chat("Mode", false).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let server = tokio::spawn(super::super::super::serve(s.clone(), listener));
    let mut client=Client::connect_strict(url).await;
    let conn=client.call("managed_connect",json!({"model":"gpt-6.2-sol","wait_ms":0})).await;
    let run=conn["run_id"].as_str().unwrap();
    let id=s.assign_pool_runtime(run,&chat).unwrap().id;
    let bound=client.call("managed_read_inbox",json!({"wait_ms":0})).await;
    assert_eq!(bound["assignment_id"],id,"Owner assignment binds on actual inbox delivery");
    let base=json!({"run_id":run,"assignment_id":id});
    (s, client, base, chat, server)
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn managed_mixed_encoding_keeps_exact_bytes_and_readable_projection_across_pages(){
    use base64::Engine;
    let (s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-mixed-output-{}",uuid::Uuid::new_v4()));fs::create_dir(&root).unwrap();
    let (raw,expected)=crate::output_text::test_mixed_capture();fs::write(root.join("capture.bin"),&raw).unwrap();
    fs::write(root.join("probe.py"),"import sys\nsys.stderr.buffer.write(open('capture.bin','rb').read())\nsys.stderr.buffer.flush()\nsys.exit(101)\n").unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();s.fixture_grant_managed_host(&chat,"host").unwrap();s.authorize_synthetic_owner_for_acceptance();
    let aid=base["assignment_id"].as_str().unwrap();let signed=s.send_user_composed_to(&chat,Some(aid),"signed mixed output fixture",&[],None).unwrap();client.call("managed_read_inbox",json!({})).await;client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
    let out=client.call("managed_exec_command",with(&base,json!({"cmd":"python -u probe.py","request_id":"mixed-encoding","output_window_bytes":32768}))).await;
    assert_eq!(out["exit_code"],101,"{out}");let mid=out["operation_id"].as_i64().unwrap();
    let first=&out["output_delta"]["stderr"];assert_eq!(first["encoding"],"base64");assert_eq!(first["text_projection"]["text"],expected);assert_eq!(base64::engine::general_purpose::STANDARD.decode(first["data"].as_str().unwrap()).unwrap(),raw);
    let mut rebuilt=Vec::new();let mut decoded=String::new();let mut cursor=json!({"stdout":0,"stderr":0});
    loop{let v=client.call("managed_get_operation",with(&base,json!({"operation_id":mid,"output_cursor":cursor,"output_window_bytes":31,"yield_time_ms":0}))).await;let p=&v["output_delta"]["stderr"];let data=p["data"].as_str().unwrap();let bytes=if p["encoding"]=="base64"{base64::engine::general_purpose::STANDARD.decode(data).unwrap()}else{data.as_bytes().to_vec()};rebuilt.extend(bytes);decoded.push_str(p["text_projection"]["text"].as_str().unwrap_or(data));let next=v["next_output_cursor"].clone();if p["has_more"]==false{break;}assert!(next["stderr"].as_u64().unwrap()>cursor["stderr"].as_u64().unwrap());cursor=next;}
    assert_eq!(rebuilt,raw);assert_eq!(decoded,expected);assert_eq!(s.owner_tool_output_page(&chat,mid,"stderr",0).unwrap().unwrap().text,expected);
    client.close().await;server.abort();let _=server.await;fs::remove_file(root.join("probe.py")).unwrap();fs::remove_file(root.join("capture.bin")).unwrap();fs::remove_dir(&root).unwrap();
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
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
    let mut writer=client.clone();
    let gate=s.fixture_gate_next_proxy();
    let zero=json!({"stdout":0,"stderr":0});
    let request=with(&base,json!({"cmd":"python -u probe.py",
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
    let empty=client.rpc("tools/call",json!({"name":"managed_write_stdin","arguments":poll.clone()}),false).await;
    assert_eq!(empty["isError"],true,"empty stdin is not an observation endpoint");
    let held=client.call("managed_get_operation",observation_args(poll.clone())).await;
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
        let quiet=client.call("managed_get_operation",observation_args(poll.clone())).await;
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
    let still_quiet=client.call("managed_get_operation",observation_args(poll.clone())).await;
    assert_eq!(still_quiet["wait_reason"],"deadline","An invalid cursor must not deliver stdin");
    let wait=with(&poll,json!({"yield_time_ms":5000}));
    let send=async{
        tokio::time::sleep(Duration::from_millis(100)).await;
        writer.call("managed_write_stdin",with(&poll,json!({"chars":"show\n","yield_time_ms":0}))).await
    };
    let (first,_)=tokio::join!(client.call("managed_get_operation",observation_args(wait)),send);
    assert_eq!(first["wait_reason"],"output","{first}");
    assert!(first["poll_wall_time_seconds"].as_f64().unwrap()<4.0);
    // Either underlying pipe can wake the first request. Consume/retry stdout starting
    // from a known cursor; we prove data is not stolen between client pumps.
    let replay_request=with(&poll,json!({"yield_time_ms":2000,"output_window_bytes":7}));
    let deadline=tokio::time::Instant::now()+Duration::from_secs(8);
    let first_stdout=loop {
        let v=client.call("managed_get_operation",observation_args(replay_request.clone())).await;
        if v["output_delta"]["stdout"]["available_bytes"].as_u64().unwrap()>=11
            && v["output_delta"]["stderr"]["available_bytes"].as_u64().unwrap()>=2 {break v;}
        assert!(tokio::time::Instant::now()<deadline,"both fixture streams were not captured");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert_eq!(first_stdout["output_delta"]["stdout"]["data"],"first","{first_stdout}");
    assert_eq!(first_stdout["next_output_cursor"]["stdout"],5);
    assert!(first_stdout.get("stdout").is_none() && first_stdout.get("output").is_none());
    let replay=writer.call("managed_get_operation",observation_args(replay_request)).await;
    assert_eq!(replay["output_delta"]["stdout"]["data"],"first","Retrying an uncommitted range must not consume output");
    let window=client.call("managed_get_operation",observation_args(with(&poll,json!({"output_cursor":{"stdout":5,"stderr":0},
        "output_window_bytes":32768,"yield_time_ms":150})))).await;
    assert_eq!(window["output_delta"]["stdout"]["data"],"|extra","{window}");
    let mut cursor=window["next_output_cursor"].clone();
    let binary=if window["output_delta"]["stderr"]["data"]!=""{window}else{
        let next=client.call("managed_get_operation",observation_args(with(&poll,json!({"output_cursor":cursor,"yield_time_ms":300})))).await;
        cursor=next["next_output_cursor"].clone();next
    };
    assert_eq!(binary["output_delta"]["stderr"]["encoding"],"base64","{binary}");
    assert_eq!(binary["output_delta"]["stderr"]["data"],"/0U=");
    let quiet=client.call("managed_get_operation",observation_args(with(&poll,json!({"output_cursor":cursor,"yield_time_ms":150})))).await;
    assert_eq!(quiet["wait_reason"],"deadline","{quiet}");
    assert_eq!(quiet["output_delta"]["stdout"]["data"],"","Previously committed output must not repeat");
    assert_eq!(quiet["next_output_cursor"],cursor);
    assert!(quiet["last_output_age_seconds"].as_f64().unwrap()>=0.10);
    // Sending input is a distinct effect. The terminal poll can still page the
    // saved original bytes even if another client observed its last chunk.
    writer.call("managed_write_stdin",with(&poll,json!({"output_cursor":cursor,"chars":"exit\n","yield_time_ms":0}))).await;
    let done=client.call("managed_get_operation",observation_args(with(&poll,json!({"output_cursor":cursor,"output_window_bytes":32768,
        "yield_time_ms":4000})))).await;
    let done=if done["finished"]==true {done}else{
        let stop=client.call("managed_get_operation",observation_args(with(&poll,json!({"output_cursor":done["next_output_cursor"],
            "yield_time_ms":4000})))).await;
        assert_eq!(done["output_delta"]["stdout"]["data"],"SECOND","{done}");stop
    };
    assert_eq!(done["execution_phase"],"terminal","{done}");
    assert_eq!(done["exit_code"],7,"{done}");
    let copy:Value=serde_json::from_str(&s.local_copy_tool_result(&chat,mid).unwrap()).unwrap();
    assert_eq!(copy["stdout"]["data"],"first|extraSECOND");
    assert_eq!(copy["stderr"]["data"],"/0U=");
    let again=writer.call("managed_get_operation",observation_args(with(&poll,json!({"output_cursor":zero,"output_window_bytes":32768})))).await;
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
    let long=client.call("managed_exec_command",with(&base,json!({"cmd":"python -u long.py","yield_time_ms":5000,"max_output_tokens":16}))).await;
    assert_eq!(long["status"],"succeeded","{long}");
    let cap=crate::local_tool::MAX_STREAM_BYTES;
    let overflow=client.call("managed_get_operation",observation_args(with(&base,json!({"session_id":long["operation_id"],
        "chars":"","yield_time_ms":0,"output_cursor":{"stdout":cap,"stderr":0},"output_window_bytes":16})))).await;
    let page=&overflow["output_delta"]["stdout"];
    assert_eq!(page["limitation"],"output_overrun","{page}");
    assert!(page["dropped_bytes"].as_u64().unwrap()>0);
    assert_eq!(page["data"].as_str().unwrap().len(),16);
    let final_offset=page["observed_bytes"].as_u64().unwrap()-5;
    let tail=client.call("managed_get_operation",observation_args(with(&base,json!({"session_id":long["operation_id"],
        "chars":"","yield_time_ms":0,"output_cursor":{"stdout":final_offset,"stderr":0}})))).await;
    assert_eq!(tail["output_delta"]["stdout"]["data"],"FINAL");
    assert_eq!(tail["has_more_output"],false);
    let found=client.call("managed_get_operation",with(&base,json!({"operation_id":long["operation_id"],"output_find":"FINAL"}))).await;
    assert_eq!(found["output_search"]["capture_loss"],true);
    assert_eq!(found["output_search"]["complete"],false);
    assert_eq!(found["output_search"]["matches"],json!([{"stream":"stdout","start_offset":final_offset,"end_offset":final_offset+5}]));
    let copy:Value=serde_json::from_str(&s.local_copy_tool_result(&chat,long["operation_id"].as_i64().unwrap()).unwrap()).unwrap();
    assert!(copy["stdout"]["omitted_bytes"].as_u64().unwrap()>0);
    assert!(copy["stdout"]["tail"]["data"].as_str().unwrap().ends_with("FINAL"));
    fs::remove_file(root.join("probe.py")).unwrap();
    fs::remove_file(root.join("long.py")).unwrap();
    fs::remove_dir(&root).unwrap();
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=5)]
async fn default_slots_separate_shells_and_patches_keep_shared_root_fences_and_accepted_queue(){
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();let root=target.join(format!("slot-shell-scheduling-{}",uuid::Uuid::new_v4()));
    let a=root.join("a");let b=root.join("b");let nested=a.join("nested");fs::create_dir_all(&nested).unwrap();fs::create_dir(&b).unwrap();s.authorize_synthetic_owner_for_acceptance();
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let url=format!("http://{}/mcp",listener.local_addr().unwrap());let server=tokio::spawn(super::super::super::serve(s.clone(),listener));
    let mut routes=Vec::new();
    // A and B have independent roots. C is exactly overlapping A; D nested.
    for (i,p) in [&a,&b,&a,&nested].into_iter().enumerate(){
        let chat=s.create_pool_chat(&format!("Slot scheduling {i}"),false).unwrap();s.set_project_root(&chat,Some(p)).unwrap();s.fixture_grant_managed_host(&chat,"host").unwrap();
        let mut client=Client::connect_strict(url.clone()).await;let conn=client.call("managed_connect",json!({"slot_id":i+1,"model":"gpt-6.2-sol"})).await;let run=conn["run_id"].as_str().unwrap().to_owned();let ass=s.assign_pool_runtime(&run,&chat).unwrap();let task=s.send_user_composed_to(&chat,Some(&ass.id),"Signed isolated scheduling fixture",&[],None).unwrap();client.call("managed_read_inbox",json!({})).await;client.accept_fixture(json!({"message_id":task})).await;routes.push((client,run,chat,task));
    }
    let [(mut ca,_,_,ta),(mut cb,_,_,tb),(mut cc,rc,chatc,tc),(mut cd,_,chatd,td)]:[_;4]=routes.try_into().ok().unwrap();
    let hold=ca.call("managed_exec_command",json!({"cmd":"Write-Output 'A_READY'; [void][Console]::ReadLine(); Write-Output 'A_DONE'","pipe_input":true,"wait_until":"output","yield_time_ms":5000})).await;let oa=hold["operation_id"].as_i64().unwrap();assert_eq!(hold["execution_phase"],"running","{hold}");
    let direct=cb.call("managed_exec_command",json!({"cmd":"Write-Output 'B_DONE'","yield_time_ms":5000})).await;assert_eq!(direct["exit_code"],0,"{direct}");assert!(direct.to_string().contains("B_DONE"));
    let patch=cb.call("managed_apply_patch",json!({"patch":"*** Begin Patch\n*** Add File: b.txt\n+B_PATCH\n*** End Patch"})).await;assert_eq!(patch["status"],"succeeded","{patch}");assert_eq!(fs::read_to_string(b.join("b.txt")).unwrap().trim(),"B_PATCH");
    assert_eq!(ca.call("managed_get_operation",json!({"operation_id":oa,"yield_time_ms":0})).await["execution_phase"],"running");
    let queued=cc.call("managed_exec_command",json!({"cmd":"[IO.File]::WriteAllText((Join-Path (Get-Location) 'c.txt'),'C'); Write-Output 'C_DONE'","request_id":"aged-c","yield_time_ms":0})).await;let oc=queued["operation_id"].as_i64().unwrap();assert_eq!(queued["status"],"queued","{queued}");assert_eq!(queued["queue_reason"],"conflicting_operation_active");
    let blocked=cd.call("managed_exec_command",json!({"cmd":"[IO.File]::WriteAllText((Join-Path (Get-Location) 'd.txt'),'NEVER')","yield_time_ms":0})).await;let od=blocked["operation_id"].as_i64().unwrap();assert_eq!(blocked["status"],"queued","{blocked}");assert!(!nested.join("d.txt").exists());cd.close().await;
    s.age_demo_pool_contact(&rc).unwrap(); // >90s, no further C RPC before it actually executes.
    let done=ca.call("managed_write_stdin",json!({"session_id":oa,"chars":"release\n","yield_time_ms":5000})).await;assert!(done.to_string().contains("A_DONE"),"{done}");
    tokio::time::timeout(Duration::from_secs(10),async{loop{let raw=s.history(&chatc).unwrap().into_iter().find(|r|r.id==oc).unwrap();let call:crate::local_tool::Call=serde_json::from_str(&raw.text).unwrap();if !call.in_flight(){assert_eq!(call.status,"succeeded","{call:?}");break;}tokio::time::sleep(Duration::from_millis(20)).await;}}).await.unwrap();
    let c=cc.call("managed_get_operation",json!({"operation_id":oc})).await;assert_eq!(c["exit_code"],0);assert!(c.to_string().contains("C_DONE"));assert_eq!(fs::read(a.join("c.txt")).unwrap(),b"C");
    let raw=s.history(&chatd).unwrap().into_iter().find(|r|r.id==od).unwrap();let call:crate::local_tool::Call=serde_json::from_str(&raw.text).unwrap();assert_eq!(call.status,"expired","{call:?}");assert!(!nested.join("d.txt").exists());
    server.abort();fs::remove_file(b.join("b.txt")).unwrap();fs::remove_file(a.join("c.txt")).unwrap();fs::remove_dir(&nested).unwrap();fs::remove_dir(&a).unwrap();fs::remove_dir(&b).unwrap();fs::remove_dir(&root).unwrap();
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn worker_slot_backlog_limits_are_independent_both_directions_on_same_project(){
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();let root=target.join(format!("slot-backlog-{}",uuid::Uuid::new_v4()));fs::create_dir(&root).unwrap();s.authorize_synthetic_owner_for_acceptance();
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let url=format!("http://{}/mcp",listener.local_addr().unwrap());let server=tokio::spawn(super::super::super::serve(s.clone(),listener));
    let mut routes=Vec::new();for i in 0..2{let chat=s.create_pool_chat(&format!("Queue {i}"),false).unwrap();s.set_project_root(&chat,Some(&root)).unwrap();s.fixture_grant_managed_host(&chat,"host").unwrap();let mut client=Client::connect_strict(url.clone()).await;let conn=client.call("managed_connect",json!({"slot_id":i+1})).await;let ass=s.assign_pool_runtime(conn["run_id"].as_str().unwrap(),&chat).unwrap();let mid=s.send_user_composed_to(&chat,Some(&ass.id),"Signed isolated queue capacity",&[],None).unwrap();client.call("managed_read_inbox",json!({})).await;client.accept_fixture(json!({"message_id":mid})).await;routes.push((client,mid));}
    let [(mut a,ta),(mut b,tb)]:[_;2]=routes.try_into().ok().unwrap();
    for round in 0..2{let (hot,cold,ht,ct)=if round==0{(&mut a,&mut b,ta,tb)}else{(&mut b,&mut a,tb,ta)};
        let hold=hot.call("managed_exec_command",json!({"cmd":"Write-Output 'READY'; [void][Console]::ReadLine()","pipe_input":true,"wait_until":"output","yield_time_ms":5000})).await;assert_eq!(hold["execution_phase"],"running","{hold}");
        let mut queued=Vec::new();for n in 0..64{let r=hot.call("managed_exec_command",json!({"cmd":"throw 'queued fixture must not run'","request_id":format!("saturation-{round}-{n}"),"yield_time_ms":0})).await;assert_eq!(r["status"],"queued","{r}");queued.push(r["operation_id"].as_i64().unwrap());}
        let full=hot.rpc("tools/call",json!({"name":"managed_exec_command","arguments":{"cmd":"throw 'over capacity'","yield_time_ms":0}}),false).await;assert_eq!(full["isError"],true,"{full}");assert!(full.to_string().contains("LOCAL_QUEUE_FULL"),"{full}");
        let other=cold.call("managed_exec_command",json!({"cmd":"Write-Output 'OTHER_DONE'","request_id":format!("other-{round}"),"yield_time_ms":0})).await;assert_eq!(other["status"],"queued","B has an independent slot budget but same-root conflict {other}");
        for id in queued{let r=hot.call("managed_cancel_operation",json!({"operation_id":id})).await;assert_eq!(r["status"],"cancelled","{r}");}
        hot.call("managed_write_stdin",json!({"session_id":hold["session_id"],"chars":"release\n","yield_time_ms":5000})).await;
        let done=cold.call("managed_get_operation",json!({"operation_id":other["operation_id"],"wait_until":"exit","yield_time_ms":5000})).await;assert_eq!(done["exit_code"],0,"{done}");assert!(done.to_string().contains("OTHER_DONE"));
    }
    server.abort();fs::remove_dir(&root).unwrap();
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
    let mut routes=Vec::new();
    for i in 0..=20 {
        let chat=s.create_pool_chat(&format!("Synthetic {i}"),false).unwrap();
        s.set_project_root(&chat,Some(&root)).unwrap();
        s.fixture_grant_managed_host(&chat,if i==20{"host"}else{"host_parallel"}).unwrap();
        let mut client=Client::connect_strict(url.clone()).await;
        let conn=client.call("managed_connect",json!({"model":"gpt-6.2-sol","wait_ms":0})).await;
        let run=conn["run_id"].as_str().unwrap();
        let assignment=s.assign_pool_runtime(run,&chat).unwrap();
        let signed=s.send_user_composed_to(&chat,Some(&assignment.id),"signed benign process fixture",&[],None).unwrap();
        routes.push((client,json!({"run_id":run,"assignment_id":assignment.id}),signed));
    }
    let mut jobs=tokio::task::JoinSet::new();
    let start_process=|(mut client,base,signed):(Client,Value,i64)|async move{
        client.call("managed_read_inbox",json!({})).await;
        client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
        let start=client.call("managed_exec_command",with(&base,json!({"cmd":"python -u hold.py",
            "pipe_input":true,"timeout_ms":60000,"yield_time_ms":0,"output_cursor":{"stdout":0,"stderr":0}}))).await;
        (client,base,start)
    };
    for pair in routes[..20].iter().cloned() {
        let begin=start_process(pair);
        jobs.spawn(async move{
            let (mut client,base,start)=begin.await;
            let mid=start["session_id"].as_i64().expect("process receipt");
            let poll=with(&base,json!({"session_id":mid,"chars":"","output_cursor":{"stdout":0,"stderr":0},"yield_time_ms":5000}));
            let ready=if start["output_delta"]["stdout"]["data"].as_str().is_some_and(|s|s.contains("READY")){start}else{
                client.call("managed_get_operation",observation_args(poll.clone())).await
            };
            assert_eq!(ready["execution_phase"],"running","{ready}");
            assert!(ready["output_delta"]["stdout"]["data"].as_str().unwrap().contains("READY"),"{ready}");
            (client,poll,ready["next_output_cursor"].clone())
        });
    }
    let mut living=Vec::new();
    while let Some(join)=jobs.join_next().await{living.push(join.unwrap());}
    assert_eq!(living.len(),20,"all 20 real processes reached their simultaneous wait barrier");
    let (mut owner,base,queued)=start_process(routes[20].clone()).await;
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
                let final_state=client.call("managed_get_operation",observation_args(with(&poll,json!({"output_cursor":done["next_output_cursor"]})))).await;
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
    // Two entries must reach independent worker reservations before either is
    // released: Promise.all cannot pass by executing the nested calls serially.
    let gate=s.fixture_hold_proxy_workers(2);
    let concurrent=async {
        tokio::time::timeout(std::time::Duration::from_secs(8),async{
            while gate.entered_count()<2{tokio::time::sleep(std::time::Duration::from_millis(10)).await;}
        }).await.expect("both nested reads must reach the scheduler concurrently");
        gate.release();
    };
    let before=s.local_mcp_tool_usage().unwrap();
    let (start,())=tokio::join!(client.call("managed_exec",req.clone()),concurrent);
    let after=s.local_mcp_tool_usage().unwrap();
    let old_child=before.get("managed_read_file").map_or(0,|x|x.calls);
    let old_nested=before.get("managed_read_file").map_or(0,|x|x.nested_calls);
    let old_completed=before.get("managed_read_file").map_or(0,|x|x.completed);
    assert_eq!(after["managed_read_file"].calls-old_child,2);
    assert_eq!(after["managed_read_file"].nested_calls-old_nested,2);
    assert_eq!(after["managed_read_file"].completed-old_completed,2);
    assert_eq!(after["managed_exec"].calls-before.get("managed_exec").map_or(0,|x|x.calls),1);
    assert_eq!(after["managed_exec"].nested_calls,before.get("managed_exec").map_or(0,|x|x.nested_calls));
    assert_eq!(start["output"][0], "first/second", "{start}");
    assert_eq!(start["operation_ids"].as_array().unwrap().len(), 2);
    let cell_message=start["operation_id"].as_i64().unwrap();
    assert_eq!(s.owner_code_mode_source(&chat,cell_message).unwrap().as_deref(),Some(js));
    assert!(s.owner_code_mode_source("foreign-chat",cell_message).is_err());
    let history=s.history(&chat).unwrap();
    let row=|id:i64|serde_json::from_str::<crate::local_tool::Call>(
       &history.iter().find(|m|m.id==id).unwrap().text).unwrap();
    let parent=row(cell_message);
    assert_eq!(parent.status,"running","actual node not yet done");
    assert!(parent.stdout.contains("first/second"));
    assert!(matches!(parent.operation,crate::local_tool::Operation::CodeMode{..}));
    assert!(!history.iter().find(|m|m.id==cell_message).unwrap().text.contains("const pair"),"owner source stays outside general history projection");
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
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(json!({"message_id":signed})).await;
    let cmd = if cfg!(windows) {
        "Write-Output 'hello'"
    } else {
        "echo hello"
    };
    let shell=client.call("managed_exec",with(&base,json!({"code":format!("return (await tools.exec_command({{cmd:\"{cmd}\",wait_until:\"exit\"}})).output_delta.stdout.data.trim()")}))).await;
    assert_eq!(shell["output"][0], "hello", "{shell}");
    let change = with(
        &base,
        json!({"code":r#"const first=await tools.read_file({path:'b'}); text(first.output); await yield_control(); await sleep(1000); await tools.apply_patch({patch:"*** Begin Patch\n*** Delete File: b\n*** End Patch"});"#}),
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
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(json!({"message_id":mid})).await;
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
    let mut client_a=owner.clone();
    let mut client_b=owner.clone();
    let mut inbox=owner.clone();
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
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(json!({"message_id":mid})).await;
    let patch="*** Begin Patch\n*** Update File: src/main.rs\n@@\n-fn main() { let _n = 1; }\n+fn main() { let _n = missing_fixture_name; }\n*** End Patch";
    let code=format!(r#"const before=await tools.read_file({{path:"src/main.rs"}});
const patch=await tools.apply_patch({{patch:{}}});
let build=await tools.exec_command({{cmd:"cargo build --offline --locked --quiet --message-format=json",yield_time_ms:250,timeout_ms:20000}});
while(!build.finished&&!build.steering){{
  build=await tools.get_operation({{operation_id:build.operation_id,wait_until:"exit",yield_time_ms:1000}});
}}
return {{before:before.status,patch:patch.status,exit:build.exit_code,kind:build.error?.code,
 diagnostics:build.diagnostics,stderr:build.output_delta.stderr.data,build_receipt:build.operation_id}};"#,json!(patch));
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
    let found=client.call("managed_get_operation",with(&base,json!({"operation_id":id,"output_find":"E0425|missing_fixture_name","output_find_mode":"regex","output_find_context":5}))).await;
    assert!(found["output_search"]["matches"].as_array().unwrap().iter().any(|m|m["stream"]=="stdout"&&m["context"]["data"].as_str().is_some_and(|s|s.contains("E0425")||s.contains("missing_fixture_name"))),"{found}");
    assert!(found["output_search"]["context_bytes"].as_u64().unwrap()<=8192);
    assert_eq!(build.trace.unwrap().parent_message_id,result["operation_id"].as_i64().unwrap());
    assert_eq!(crate::project_context::canonical_directory(&root).unwrap(),root);
    assert_eq!(root.parent(),Some(target.as_path()));
    fs::remove_dir_all(&root).unwrap();
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn task_plan_http_is_chat_scoped_validated_and_revisioned(){
    let (s,mut client,base,chat,server)=coding_fixture().await;
    assert_eq!(client.call("managed_get_plan",json!({})).await["revision"],0);
    let steps=json!([{"step":"Inspect source","description":"Compare the expected and observed behavior.","status":"in_progress"},{"step":"Verify result","status":"pending"}]);
    let update=with(&base,json!({"expected_revision":0,"request_id":"initial","plan":steps,"explanation":"Fixture goal","work_context":"Fixture checkout examined"}));
    let aid=base["assignment_id"].as_str().unwrap();
    let msg=s.send_user_composed_to(&chat,Some(aid),"plan fixture",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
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
    let mut other=client.clone();
    let next=|key:&str|with(&base,json!({"expected_revision":1,"request_id":key,"plan":[{"step":key,"status":"completed"}],"verification_note":"One test passed"}));
    let attempt=|parameters:Value|json!({"name":"managed_update_plan","arguments":parameters});
    let (a,b)=tokio::join!(client.rpc("tools/call",attempt(next("A")),false),
        other.rpc("tools/call",attempt(next("B")),false));
    assert_ne!(a.get("isError").and_then(Value::as_bool).unwrap_or(false),b.get("isError").and_then(Value::as_bool).unwrap_or(false));
    assert_eq!(client.call("managed_get_plan",json!({})).await["revision"],2);
    let saved=s.local_plan(&chat).unwrap();
    assert_eq!(saved.revision,2);
    assert_eq!(saved.work_context.as_deref(),Some("Fixture checkout examined"));
    assert_eq!(saved.verification_note.as_deref(),Some("One test passed"));
    assert!(initial["owner_message_id"].is_null());assert!(initial["plan_id"].is_string());
    assert_eq!(initial["task_state"],"active");
    let follow=s.send_user_composed_to(&chat,Some(aid),"Change the fixture plan.",&[],None).unwrap();
    assert_eq!(client.call("managed_get_plan",json!({})).await["task_state"],"active");
    let alias_plan=with(&base,json!({"expected_revision":2,"request_id":"codex-shape","plan":steps,
        "explanation":null}));
    let alias=client.call("managed_update_plan",alias_plan.clone()).await;
    assert_eq!(alias["revision"],3,"pending owner steering does not block plan presentation");
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":follow}))).await;
    let replay=client.call("managed_update_plan",alias_plan).await;
    for key in ["plan_id","revision","steps","task_state","verification_note","work_context"]{assert_eq!(replay[key],alias[key]);}
    assert!(alias["steering_inbox"]["messages"].is_array());assert!(replay["steering_inbox"].is_null());
    assert_eq!(alias["revision"],3);
    assert!(alias["owner_message_id"].is_null());assert_eq!(alias["plan_id"],initial["plan_id"]);
    assert_eq!(alias["task_state"],"active");
    assert_eq!(alias["verification_note"],"One test passed","Checklist metadata is independent of task messages");
    let finish=client.call("managed_send_message",with(&base,json!({"request_id":uuid::Uuid::new_v4().to_string(),"kind":"final","jsx":"<Document><Text>Fixture completed.</Text></Document>","finish_through_message_id":follow}))).await;
    assert_eq!(finish["finished_through_message_id"],follow,"{finish}");
    let final_plan=s.local_plan(&chat).unwrap();
    assert_eq!(final_plan.task_state,Some(crate::task_plan::TaskState::Active));
    assert_eq!(final_plan.steps[0].status,crate::task_plan::Status::InProgress,
        "finishing conversation does not invent step completion");
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn task_plan_cancel_is_revision_fenced_and_requires_new_owner_instruction(){
    let (s,mut client,base,chat,server)=coding_fixture().await;
    let aid=base["assignment_id"].as_str().unwrap();
    let msg=s.send_user_composed_to(&chat,Some(aid),"First task",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":msg}))).await;
    let args=|key,revision|with(&base,json!({"request_id":key,"expected_revision":revision,
        "plan":[{"step":"Fixture check","status":"in_progress"}],"verification_note":"Durable evidence"}));
    let before=client.call("managed_update_plan",args("first",0)).await;
    assert_eq!(before["revision"],1);
    let cancel=s.cancel_local_plan(&chat,1).unwrap();
    assert_eq!(cancel.revision,2);
    assert!(s.cancel_local_plan(&chat,1).is_err());
    let after=client.call("managed_get_plan",json!({})).await;
    assert_eq!(after["task_state"],"cancelled");
    assert_eq!(after["verification_note"],"Durable evidence");
    for update in [args("first",0),args("retry",2)]{
        let refused=client.rpc("tools/call",json!({"name":"managed_update_plan","arguments":update}),false).await;
        assert_eq!(refused["isError"],true,"cancelled plan cannot be revived by old assignment messages");
    }
    let next=s.send_user_composed_to(&chat,Some(aid),"New task",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":next}))).await;
    let opened=client.call("managed_update_plan",with(&args("new",2),json!({"plan_action":"replace"}))).await;
    assert_eq!(opened["revision"],3);
    assert!(opened["owner_message_id"].is_null());assert_ne!(opened["plan_id"],before["plan_id"]);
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

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[cfg(windows)]
#[ignore = "uses the installed Codex app-server with an isolated home, Python test MCP server and Node"]
async fn coding_bridge_real_app_server() { coding_bridge_fixture(false).await; }
#[tokio::test(flavor="multi_thread",worker_threads=3)]
#[ignore = "uses installed Codex app-server with an isolated home and local HTTP MCP fixture"]
async fn patchable_http_structured_external_mcp() { coding_bridge_fixture(true).await; }

#[derive(Clone)]
struct PatchEcho;
impl rmcp::ServerHandler for PatchEcho {
    fn get_info(&self)->rmcp::model::ServerConfig{
        rmcp::model::ServerConfig::new(rmcp::model::ServerCapabilities::builder().enable_tools().enable_resources().build())
    }
    async fn list_tools(&self,_:Option<rmcp::model::PaginatedRequestParams>,_:rmcp::service::RequestContext<rmcp::RoleServer>)->std::result::Result<rmcp::model::ListToolsResult,rmcp::model::ErrorData>{
        Ok(rmcp::model::ListToolsResult{tools:vec![rmcp::model::Tool::new("echo","fixture echo",std::sync::Arc::new(json!({"type":"object"}).as_object().unwrap().clone()))],..Default::default()})
    }
    async fn call_tool(&self,req:rmcp::model::CallToolRequestParams,_:rmcp::service::RequestContext<rmcp::RoleServer>)->std::result::Result<rmcp::model::CallToolResponse,rmcp::model::ErrorData>{
        let args=Value::Object(req.arguments.unwrap_or_default());
        if let Some(ms)=args["delay_ms"].as_u64(){tokio::time::sleep(std::time::Duration::from_millis(ms.min(5000))).await;}
        let word=args["word"].as_str().unwrap_or("empty");
        let text=if let Some(value)=args.pointer("/nested/a/1"){format!("{word}|{value}")}else{word.to_owned()};
        Ok(rmcp::model::CallToolResponse::Complete(rmcp::model::CallToolResult::success(vec![rmcp::model::ContentBlock::text(text)])))
    }
}
async fn coding_bridge_fixture(http:bool) {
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
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
    let http_server=if http {
        use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig,StreamableHttpService,session::local::LocalSessionManager};
        use tower_service::Service;
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        fs::write(home.join("config.toml"),format!("[mcp_servers.fixture]\nurl={}\n",json!(format!("http://{}/mcp",listener.local_addr().unwrap())))).unwrap();
        let service=StreamableHttpService::new(||Ok(PatchEcho),std::sync::Arc::new(LocalSessionManager::default()),StreamableHttpServerConfig::default().with_json_response(true));
        Some(tokio::spawn(async move {
            while let Ok((stream,_))=listener.accept().await{
                let service=service.clone();
                tokio::spawn(async move{
                    let _=hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(stream),hyper::service::service_fn(move |req|{let mut svc=service.clone();async move{svc.call(req).await}})).await;
                });
            }
        }))
    } else {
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
 result={'initialize':{'protocolVersion':d.get('params',{}).get('protocolVersion'),'serverInfo':{'name':'fake','version':'1'},'capabilities':{'tools':{},'resources':{}}},'tools/list':{'tools':[{'name':'echo','description':'fixture echo','inputSchema':{'type':'object'}}]},'tools/call':{'content':[{'type':'text','text':d.get('params',{}).get('arguments',{}).get('word','empty')}]},'resources/list':{'resources':[{'name':'note','uri':'test://note'}]},'resources/templates/list':{'resourceTemplates':[{'name':'sample','uriTemplate':'test://{name}'}]},'resources/read':{'contents':[{'uri':'test://note','text':'yes'}]}}.get(m,{})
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
    None};
    s.fixture_bridge_home(home);
    if !http {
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
    const r=await tools.call_mcp_tool({server:t.server,tool:t.tool,arguments:{word:"through-js"}});
    return r.mcp.content[0].text;"#;
    let reply = client
        .call("managed_exec", with(&base, json!({"code":js.replace("OWNER",&signed.to_string())})))
        .await;
    assert_eq!(reply["output"][0], "through-js", "{reply}");
    }
    let original=client.call("managed_call_mcp_tool",json!({"server":"fixture","tool":"echo","arguments":{"word":"first","nested":{"a":[1,2]}},"request_id":"mcp-source"})).await;
    assert_eq!(original["mcp"]["content"][0]["text"],if http{"first|2"}else{"first"},"{original}");
    let patch=json!({"patch_from":{"operation_id":original["operation_id"],"changes":[{"path":"/arguments/word","value":"second"},{"path":"/arguments/nested/a/1","value":3}]},"request_id":"mcp-patched"});
    let updated=client.call("managed_call_mcp_tool",patch.clone()).await;
    assert_eq!(updated["mcp"]["content"][0]["text"],if http{"second|3"}else{"second"},"{updated}");
    assert_eq!(updated["patched_from_operation_id"],original["operation_id"]);
    assert_ne!(updated["operation_id"],original["operation_id"]);
    let duplicate=client.call("managed_call_mcp_tool",patch).await;assert_eq!(duplicate["operation_id"],updated["operation_id"]);
    let invalid=client.rpc("tools/call",json!({"name":"managed_call_mcp_tool","arguments":{"patch_from":{"operation_id":original["operation_id"],"changes":[{"path":"/server","value":"other"}]},"request_id":"mcp-denied"}}),false).await;
    assert_eq!(invalid["isError"],true,"{invalid}");
    let refusal=client.rpc("tools/call",json!({"name":"managed_call_mcp_tool","arguments":with(&base,json!({"server":"agent_chat","tool":"managed_status"}))}),false).await;
    assert_eq!(refusal["isError"], true);
    if http&&std::env::var("AGENT_CHAT_TEST_EXPECT_MCP_TIMEOUT").as_deref()==Ok("1"){
        let args=json!({"server":"fixture","tool":"echo","arguments":{"word":"slow","delay_ms":5000},"request_id":"timed-mcp","yield_time_ms":5000});
        let mut r=client.call("managed_call_mcp_tool",args.clone()).await;while r["finished"]!=true{r=client.call("managed_get_operation",json!({"operation_id":r["operation_id"],"yield_time_ms":1000})).await;}
        assert_eq!(r["status"],"unknown","{r}");assert!(r.to_string().contains("effects may be unknown"));let replay=client.call("managed_call_mcp_tool",args).await;assert_eq!(replay["operation_id"],r["operation_id"]);assert_eq!(replay["status"],"unknown");
        // The authorized remote effect may finish after our observation timeout.
        // Let that exact old receipt arrive, then prove a new independent call
        // cannot accidentally consume it or repeat the timed-out effect.
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        let next=client.call("managed_call_mcp_tool",json!({"server":"fixture","tool":"echo","arguments":{"word":"after-timeout"},"request_id":"after-timed-mcp","yield_time_ms":5000})).await;
        assert_eq!(next["mcp"]["content"][0]["text"],"after-timeout","{next}");assert_ne!(next["operation_id"],r["operation_id"]);
        eprintln!("Isolated real MCP timeout, replay fence, late-response separation PASS");
    }
    s.begin_app_shutdown();
    drop(client);
    server.abort();let _=server.await;
    if let Some(http_server)=http_server{http_server.abort();let _=http_server.await;}
    drop(s);
    let mut last_error=None;
    for _ in 0..50 {
        match fs::remove_dir_all(&root) {Ok(())=>return,Err(e)=>last_error=Some(e)}
        tokio::time::sleep(Duration::from_millis(100)).await
    }
    // The Windows Codex fixture may keep an empty home directory open until
    // its test process exits. Preserve the isolated ignored scratch directory
    // in this specific sharing-violation case; all MCP assertions ran above.
    if http && last_error.as_ref().and_then(|e|e.raw_os_error())==Some(32){
        eprintln!("Structured MCP assertions passed; Windows retained fixture directory handle until process exit");return;
    }
    panic!("Temporary directory not released: {last_error:?}")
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
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
    let cmd=format!("{}[Console]::Write('LONG_SCRIPT_END')\n",format!("# {}\n","\u{0416}".repeat(64)).repeat(100));
    assert!(cmd.len()>8192&&cmd.lines().count()>80);
    for tty in [false,true] {
        let r=client.call("managed_exec_command",with(&base,json!({"cmd":cmd,"tty":tty,"yield_time_ms":5000,"wait_until":"exit"}))).await;
        assert_eq!(r["exit_code"],0,"{r}");
        let out=r["output_delta"]["stdout"]["data"].as_str().unwrap();
        assert_eq!(crate::local_tool::vt_preview(out).trim(),"LONG_SCRIPT_END","{r}");
    }
    let too_large=format!("# {}\n[Console]::Write('MUST_NOT_RUN')","x".repeat(33_000));
    let r=client.call("managed_exec_command",with(&base,json!({"cmd":too_large,"yield_time_ms":5000}))).await;
    assert_eq!(r["status"],"failed","{r}");
    assert!(r["error"]["message"].as_str().unwrap().contains("32,767 UTF-16"),"{r}");
    assert!(r["exit_code"].is_null()&&r["output_delta"]["stdout"]["data"]=="","{r}");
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
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":signed}))).await;
    let live=with(&base,json!({"cmd":"python many.py","yield_time_ms":5000,"wait_until":"exit"}));
    let wire=client.rpc("tools/call",json!({"name":"managed_exec_command","arguments":live}),false).await;
    assert_eq!(wire["content"],json!([]));
    let preview=&wire["structuredContent"];
    assert_eq!(preview["status"],"succeeded","{:?}",preview["error"]);
    assert_eq!(preview["output_budget"]["max_output_tokens"],10000);
    assert_eq!(preview["output_budget"]["max_raw_bytes"],40000);
    assert!(preview["output_delta"]["stdout"]["data"].as_str().unwrap().len()+preview["output_delta"]["stderr"]["data"].as_str().unwrap().len()<=40000);
    assert_eq!(preview["has_more_output"],true);
    assert!(preview.get("stdout").is_none() && preview.get("stderr").is_none());
    let prefix=with(&base,json!({"session_id":preview["operation_id"],"chars":"","yield_time_ms":0}));
    let request=|cursor:&Value,max:u64|with(&prefix,json!({"output_cursor":cursor,"max_output_tokens":max,"output_window_bytes":32768}));
    let zero=json!({"stdout":0,"stderr":0});
    let small=client.call("managed_get_operation",observation_args(request(&zero,11))).await;
    let again=client.call("managed_get_operation",observation_args(request(&zero,11))).await;
    assert_eq!(small["output_delta"],again["output_delta"]);
    assert_eq!(small["output_budget"]["max_raw_bytes"],44);
    assert!(small["next_output_cursor"]["stdout"].as_u64().unwrap()>0);
    assert!(small["next_output_cursor"]["stderr"].as_u64().unwrap()>0);
    assert!(small.get("stdout").is_none()&&small.get("stderr").is_none()&&small.get("output").is_none());
    let mut cursor=zero;
    let mut captured=[vec![],vec![]];
    let mut done=false;
    for _ in 0..64 {
        let v=client.call("managed_get_operation",observation_args(request(&cursor,1024))).await;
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
    for name in ["managed_exec_command","managed_write_stdin","managed_get_operation"] {
        let tool=catalog.iter().find(|t|t["name"]==name).expect("shell tool in catalog");
        assert!(tool["inputSchema"]["properties"].get("output_format").is_none());
    }
    for format in ["legacy","compact"] {
        let retired=client.rpc("tools/call",json!({"name":"managed_get_operation","arguments":
            with(&observation_args(request(&json!({"stdout":0,"stderr":0}),11)),json!({"output_format":format}))}),false).await;
        assert_eq!(retired["isError"],true,"{retired}");
    }
    fs::remove_file(root.join("many.py")).unwrap();
    fs::remove_dir(&root).unwrap();
    server.abort();
}
#[cfg(windows)]
#[tokio::test(flavor="multi_thread",worker_threads=3)]
#[ignore="explicit timing fixture; use --ignored --nocapture"]
async fn audit_tool_latency_pairs(){
    let(s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-timing-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("fixture.txt"),b"synthetic latency bytes").unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    s.fixture_grant_managed_host(&chat,"host").unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let aid=base["assignment_id"].as_str().unwrap();
    let mid=s.send_user_composed_to(&chat,Some(aid),"Synthetic latency fixture",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":mid}))).await;
    for (name,cmd,expected) in [
        ("short","Write-Output 'LATENCY_OK'","LATENCY_OK"),
        ("hash","[BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash([IO.File]::ReadAllBytes((Join-Path (Get-Location) 'fixture.txt')))).Replace('-','')",""),
        ("sleep","Start-Sleep -Milliseconds 1200; Write-Output 'LATENCY_OK'","LATENCY_OK")
    ]{
        let mut rows=Vec::new();
        for i in 0..=10 {
            let start=std::time::Instant::now();
            let native=std::process::Command::new("powershell.exe").args(["-NoProfile","-NonInteractive","-Command",cmd]).current_dir(&root).output().unwrap();
            let native_ms=start.elapsed().as_secs_f64()*1000.;
            assert!(native.status.success());
            let native_text=String::from_utf8_lossy(&native.stdout).trim().to_owned();
            if !expected.is_empty(){assert_eq!(native_text,expected);}
            let trace=uuid::Uuid::new_v4().to_string();
            let start=std::time::Instant::now();
            let reply=client.call("managed_exec_command",with(&base,json!({"cmd":cmd,
                "request_id":format!("latency-{name}-{i}"),"trace_id":trace,"wait_until":"exit",
                "yield_time_ms":10000,"output_cursor":{"stdout":0,"stderr":0}}))).await;
            let managed_ms=start.elapsed().as_secs_f64()*1000.;
            assert_eq!(reply["exit_code"],0);
            assert_eq!(reply["output_delta"]["stdout"]["data"].as_str().unwrap().trim(),native_text);
            rows.push(json!({"iteration":i,"trace_id":trace,"native_ms":native_ms,"managed_ms":managed_ms,
                "process_seconds":reply["process_elapsed_seconds"],"poll_seconds":reply["poll_wall_time_seconds"],
                "app_headers_us":client.last_app_us}));
        }
        eprintln!("AUDIT_LATENCY {} {}",name,json!(rows));
    }
    let mut status=Vec::new();
    for _ in 0..10{
        let t=std::time::Instant::now(); client.call("managed_status",json!({
            "trace_id":uuid::Uuid::new_v4().to_string()
        })).await;
        status.push(t.elapsed().as_secs_f64()*1000.);
    }
    eprintln!("AUDIT_STATUS {}",json!(status));
    server.abort();
}

// Extended typed-search HTTP fixtures share this module's isolated setup.
mod typed_search_tests { include!("mcp_typed_search_tests.rs"); }
mod scope_tests { include!("mcp_scope_tests.rs"); }
#[cfg(windows)]
#[tokio::test(flavor="multi_thread",worker_threads=3)]
#[ignore="explicit timing fixture; use --ignored --nocapture"]
async fn audit_latency_phase_attribution(){
    let(s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-phase-timing-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    s.fixture_grant_managed_host(&chat,"host").unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let aid=base["assignment_id"].as_str().unwrap();
    let mid=s.send_user_composed_to(&chat,Some(aid),"Synthetic phase fixture",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":mid}))).await;
    // Controlled offsets exercise the interpretation of the observation
    // boundary, not the unobservable native Dot admission path.
    let mut phases=Vec::new();
    for (name,before,inside,after) in [("control",0,0,0),("before_http",300,0,0),("process",0,300,0),("after_http",0,0,300)] {
        let whole=std::time::Instant::now();
        tokio::time::sleep(Duration::from_millis(before)).await;
        let http=std::time::Instant::now();
        let cmd=if inside==0{"Write-Output 'LATENCY_OK'".to_owned()}else{format!("Start-Sleep -Milliseconds {inside}; Write-Output 'LATENCY_OK'")};
        let trace=uuid::Uuid::new_v4().to_string();
        let reply=client.call("managed_exec_command",with(&base,json!({"cmd":cmd,
            "trace_id":trace,"wait_until":"exit","yield_time_ms":10000}))).await;
        let http_ms=http.elapsed().as_secs_f64()*1000.;
        tokio::time::sleep(Duration::from_millis(after)).await;
        let whole_ms=whole.elapsed().as_secs_f64()*1000.;
        assert_eq!(reply["exit_code"],0);
        let poll_ms=reply["poll_wall_time_seconds"].as_f64().unwrap()*1000.;
        let process_ms=reply["process_elapsed_seconds"].as_f64().unwrap()*1000.;
        if before+after>0{assert!(whole_ms-http_ms>=280.);}
        if inside>0{assert!(process_ms>=280.&&http_ms>=process_ms-10.);}
        phases.push(json!({"phase":name,"whole_ms":whole_ms,"http_ms":http_ms,"poll_ms":poll_ms,"process_ms":process_ms,"trace_id":trace}));
    }
    eprintln!("AUDIT_PHASES {}",json!(phases));
    // Queue time is separate from child runtime. Occupy the exclusive host
    // profile with a real pipe-input child, then release it after 300 ms.
    let blocker=client.call("managed_exec_command",with(&base,json!({"cmd":"Write-Output 'READY'; [void][Console]::ReadLine(); Write-Output 'released'","pipe_input":true,"wait_until":"output","yield_time_ms":5000}))).await;
    assert_eq!(blocker["execution_phase"],"running");
    let trace=uuid::Uuid::new_v4().to_string();
    let queued=client.call("managed_exec_command",with(&base,json!({"cmd":"Write-Output 'QUEUED_OK'","trace_id":trace,"yield_time_ms":0}))).await;
    assert_eq!(queued["execution_phase"],"queued","{queued}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _=client.call("managed_write_stdin",with(&base,json!({"session_id":blocker["session_id"],"chars":"release\n","yield_time_ms":5000}))).await;
    let poll_trace=uuid::Uuid::new_v4().to_string();
    let done=client.call("managed_get_operation",with(&base,json!({"operation_id":queued["operation_id"],"trace_id":poll_trace,"wait_until":"exit","yield_time_ms":5000}))).await;
    assert_eq!(done["exit_code"],0,"{done}");
    assert!(done["queued_seconds"].as_f64().unwrap()>=0.28,"{done}");
    assert_eq!(done["output_delta"]["stdout"]["data"].as_str().unwrap().trim(),"QUEUED_OK");
    eprintln!("AUDIT_QUEUE {}",json!({"trace_id":trace,"poll_trace_id":poll_trace,"queued_ms":done["queued_seconds"].as_f64().unwrap()*1000.,"process_ms":done["process_elapsed_seconds"].as_f64().unwrap()*1000.,"poll_ms":done["poll_wall_time_seconds"].as_f64().unwrap()*1000.}));
    server.abort();
}
#[cfg(windows)]
#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn ordinary_command_deadline_then_lookup_without_reexecution(){
    let(s,mut client,base,chat,server)=coding_fixture().await;
    client.http=reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(30)).build().unwrap();
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-single-command-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();s.set_project_root(&chat,Some(&root)).unwrap();
    s.fixture_grant_managed_host(&chat,"host").unwrap();s.authorize_synthetic_owner_for_acceptance();
    let aid=base["assignment_id"].as_str().unwrap();
    let mid=s.send_user_composed_to(&chat,Some(aid),"one synthetic command",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":mid}))).await;
    let args=with(&base,json!({"cmd":"[IO.File]::AppendAllText((Join-Path (Get-Location) 'once.txt'),'once'); Start-Sleep -Seconds 12; Write-Output 'complete'","request_id":"single-operation","wait_until":"exit","yield_time_ms":10000}));
    let first=client.call("managed_exec_command",args.clone()).await;
    assert_eq!(first["wait_reason"],"deadline");assert_eq!(first["finished"],false);
    assert_eq!(first["next_action"],"wait");
    let done=client.call("managed_get_operation",with(&base,json!({"request_id":"single-operation","wait_until":"exit",
        "yield_time_ms":10000,"output_cursor":first["next_output_cursor"]}))).await;
    assert_eq!(done["operation_id"],first["operation_id"]);assert_eq!(done["exit_code"],0);
    assert_eq!(done["next_action"],"done");assert_eq!(done["output_complete"],true);
    assert!(done["output_delta"]["stdout"]["data"].as_str().unwrap().contains("complete"));
    let found=client.call("managed_get_operation",with(&base,json!({"operation_id":done["operation_id"],"output_find":"complete"}))).await;
    assert_eq!(found["output_search"]["complete"],true);
    assert_eq!(found["output_search"]["matches"][0]["stream"],"stdout");
    assert_eq!(found["output_search"]["matches"][0]["start_offset"],0);
    let noisy=client.call("managed_exec_command",with(&base,json!({"cmd":"[Console]::Error.WriteLine('前'); [Console]::Error.WriteLine('FAILED'); [Console]::Error.WriteLine('error'); [Console]::Error.WriteLine('после')","wait_until":"exit"}))).await;
    let found=client.call("managed_get_operation",with(&base,json!({"operation_id":noisy["operation_id"],"output_find":"FAILED|error","output_find_mode":"regex","output_find_context":2}))).await;
    let hits=found["output_search"]["matches"].as_array().unwrap();
    assert_eq!(hits.len(),2,"{found}");assert!(hits.iter().all(|m|m["stream"]=="stderr"));
    assert!(hits[0]["context"]["data"].as_str().unwrap().contains("FAILED"));
    assert!(hits[0]["context"]["data"].as_str().unwrap().contains("error"));
    assert!(hits[0]["context"]["data"].as_str().unwrap().contains("\u{524d}")&&hits[0]["context"]["data"].as_str().unwrap().contains("\u{43f}\u{43e}\u{441}\u{43b}\u{435}"),"{found}");
    let invalid=client.rpc("tools/call",json!({"name":"managed_get_operation","arguments":with(&base,json!({"operation_id":noisy["operation_id"],"output_find":"[","output_find_mode":"regex"}))}),false).await;
    assert_eq!(invalid["isError"],true);
    let again=client.call("managed_exec_command",args).await;
    assert_eq!(again["operation_id"],first["operation_id"]);
    assert_eq!(fs::read(root.join("once.txt")).unwrap(),b"once");
    server.abort();
}
#[cfg(windows)]
#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn code_cell_termination_never_reexecutes_accepted_shell(){
    let(s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("agent-chat-cell-shell-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();s.set_project_root(&chat,Some(&root)).unwrap();
    s.fixture_grant_managed_host(&chat,"host").unwrap();s.authorize_synthetic_owner_for_acceptance();
    let aid=base["assignment_id"].as_str().unwrap();
    let mid=s.send_user_composed_to(&chat,Some(aid),"one synthetic shell in a cell",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;
    client.accept_fixture(with(&base,json!({"message_id":mid}))).await;
    let code=format!(r#"const initial=await tools.exec_command({{cmd:"[IO.File]::AppendAllText((Join-Path (Get-Location) 'once.txt'),'once'); Start-Sleep -Seconds 2; Write-Output 'survived'",request_id:"cell-survive",yield_time_ms:0}}); text(initial.operation_id); await sleep(15000)"#);
    let mut initial=client.call("managed_exec",with(&base,json!({"code":code,"yield_time_ms":500}))).await;
    let deadline=tokio::time::Instant::now()+Duration::from_secs(8);
    let op=loop {
        if let Some(op)=initial["operation_ids"][0].as_i64(){break op;}
        assert_eq!(initial["status"],"running","{initial}");
        assert!(tokio::time::Instant::now()<deadline,"{initial}");
        initial=client.call("managed_wait",with(&base,json!({"cell_id":initial["cell_id"],"yield_time_ms":250}))).await;
    };
    tokio::time::timeout(Duration::from_secs(5),async{
        while !root.join("once.txt").is_file(){tokio::time::sleep(Duration::from_millis(10)).await;}
    }).await.expect("accepted child actually started before terminating its waiting cell");
    let ended=client.call("managed_wait",with(&base,json!({"cell_id":initial["cell_id"],"terminate":true,"yield_time_ms":3000}))).await;
    assert_eq!(ended["status"],"terminated");
    let done=client.call("managed_get_operation",with(&base,json!({"request_id":"cell-survive","wait_until":"exit","yield_time_ms":5000}))).await;
    assert_eq!(done["operation_id"],op);assert_eq!(done["exit_code"],0);
    assert_eq!(done["next_action"],"done");
    assert!(done["output_delta"]["stdout"]["data"].as_str().unwrap().contains("survived"));
    assert_eq!(fs::read(root.join("once.txt")).unwrap(),b"once");
    let code=format!(r#"const start=await tools.exec_command({{cmd:"Write-Output 'helper-ok'",yield_time_ms:0}}); const end=await tools.wait_operation(start,{{on_page:p=>{{if(p.output_delta.stdout.data) text(p.output_delta.stdout.data)}}}}); text(end.next_action);"#);
    let r=client.call("managed_exec",with(&base,json!({"code":code,"yield_time_ms":5000}))).await;
    let mut output=r["output"].as_array().unwrap().clone();
    let mut page=r;
    while page["status"]=="running"{
        page=client.call("managed_wait",with(&base,json!({"cell_id":page["cell_id"],"cursor":page["next_cursor"],"yield_time_ms":5000}))).await;
        output.extend(page["output"].as_array().unwrap().clone());
    }
    assert!(json!(output).to_string().contains("helper-ok")&&output.iter().any(|v|v=="done"));
    // Same exact supervisor expiry branch, shortened only in this test Store.
    s.code_cells().fixture_expiry(1500);
    let code=format!(r#"const initial=await tools.exec_command({{cmd:"[IO.File]::AppendAllText((Join-Path (Get-Location) 'expiry.txt'),'once'); Start-Sleep -Seconds 3; Write-Output 'survived-expiry'",request_id:"cell-expiry",yield_time_ms:0}}); text(initial.operation_id); await sleep(15000)"#);
    let mut page=client.call("managed_exec",with(&base,json!({"code":code,"yield_time_ms":500}))).await;
    let cell=page["cell_id"].clone();
    let deadline=tokio::time::Instant::now()+Duration::from_secs(8);
    while page["status"]=="running" {
        assert!(tokio::time::Instant::now()<deadline);
        page=client.call("managed_wait",with(&base,json!({"cell_id":cell,"yield_time_ms":500}))).await;
    }
    assert_eq!(page["status"],"failed","{page}");
    assert!(page["error"].as_str().unwrap_or("").contains("exceeded"));
    assert!(root.join("expiry.txt").is_file(),"child must have started before cell expiry");
    s.code_cells().fixture_expiry(0);
    let done=client.call("managed_get_operation",with(&base,json!({"request_id":"cell-expiry","wait_until":"exit","yield_time_ms":5000}))).await;
    assert_eq!(done["exit_code"],0,"{done}");
    assert!(done["output_delta"]["stdout"]["data"].as_str().unwrap().contains("survived-expiry"));
    assert_eq!(fs::read(root.join("expiry.txt")).unwrap(),b"once");
    server.abort();
}

mod rust_navigation_tests { include!("mcp_rust_navigation_tests.rs"); }

mod lsp_benchmark_tests { include!("mcp_lsp_benchmark_tests.rs"); }
mod dap_tests { include!("mcp_dap_tests.rs"); }
#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn streamed_large_local_files_http(){
    let (s,mut client,base,chat,server)=coding_fixture().await;
    // Search has an 8s server-side page budget; transport must leave room for
    // scheduling, admission and response rather than cut off that exact boundary.
    client.http=reqwest::Client::builder().no_proxy().timeout(std::time::Duration::from_secs(30)).build().unwrap();
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("large-local-files-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();s.set_project_root(&chat,Some(&root)).unwrap();
    let prefix="unchanged filler line 0123456789\r\n".repeat(200_000);
    let before=format!("{prefix}rare exact needle\r\nlast\r\n");
    let after=format!("{prefix}updated exact needle\r\nlast\r\n");
    fs::write(root.join("large.rs"),&before).unwrap();
    fs::write(root.join("invalid.rs"),[b'x',0xff,b'\n']).unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let task=s.send_user_composed_to(&chat,base["assignment_id"].as_str(),"signed large fixture",&[],None).unwrap();
    client.call("managed_read_inbox",json!({})).await;client.accept_fixture(json!({"message_id":task})).await;
    let args=|id:&str,path:&str,old:&str|with(&base,json!({"request_id":id,"patch":format!("*** Begin Patch\n*** Update File: {path}\n@@\n-{old}\n+updated exact needle\n*** End Patch")}));
    let response=client.call("managed_apply_patch",args("large-1","large.rs","rare exact needle")).await;
    assert_eq!(response["status"],"succeeded","{response}");assert_eq!(fs::read(root.join("large.rs")).unwrap(),after.as_bytes());
    for (id,path,old) in [("conflict","large.rs","rare exact needle"),("invalid","invalid.rs","x")] {
        let r=client.rpc("tools/call",json!({"name":"managed_apply_patch","arguments":args(id,path,old)}),false).await;
        assert_eq!(r["isError"],true,"{r}");
    }
    assert_eq!(fs::read(root.join("large.rs")).unwrap(),after.as_bytes());assert_eq!(fs::read(root.join("invalid.rs")).unwrap(),[b'x',0xff,b'\n']);
    let read=client.call("managed_read_file",with(&base,json!({"path":"large.rs","offset":200001,"limit":2}))).await;
    assert_eq!(read["output"],"updated exact needle\r\nlast\r\n","{read}");
    // Two full scans are needed for binary exclusion and matching; the 32 MiB
    // raw page budget forces an authenticated continuation on this source.
    let big=format!("{}target match\n","ordinary filler line 0123456789\n".repeat(700_000));
    fs::write(root.join("search.rs"),big).unwrap();
    let mut args=with(&base,json!({"query":"target match","scope":"text","include":["search.rs"],"limit":5}));
    let mut matches=Vec::new();let mut pages=0;
    loop{let r=client.call("managed_search_files",args.clone()).await;assert_eq!(r["status"],"succeeded","{r}");pages+=1;matches.extend(r["search"]["matches"].as_array().unwrap().iter().cloned());if let Some(c)=r["search"]["next_cursor"].as_str(){args["cursor"]=json!(c);assert!(pages<32);}else{assert_eq!(r["search"]["complete"],true,"{r}");break;}}
    assert!(pages>=2);assert_eq!(matches.len(),1);assert_eq!(matches[0]["line"],700001);
    server.abort();fs::remove_dir_all(&root).unwrap();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn comparable_limits_patch_plan_and_output_http(){
    let (s,mut client,base,chat,server)=coding_fixture().await;
    client.http=reqwest::Client::builder().no_proxy().timeout(std::time::Duration::from_secs(60)).build().unwrap();
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("comparable-limits-{}",uuid::Uuid::new_v4()));fs::create_dir(&root).unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();s.fixture_grant_managed_host(&chat,"host").unwrap();s.authorize_synthetic_owner_for_acceptance();
    let task=s.send_user_composed_to(&chat,base["assignment_id"].as_str(),"signed comparable limits",&[],None).unwrap();client.call("managed_read_inbox",json!({})).await;client.accept_fixture(json!({"message_id":task})).await;
    let mut before=String::new();let mut after=String::new();let mut patch=String::from("*** Begin Patch\n*** Update File: many.rs\n");
    for i in 0..140{let a=format!("old_{i}_{}","x".repeat(100));let b=format!("new_{i}_{}","y".repeat(100));before.push_str(&format!("{a}\n"));after.push_str(&format!("{b}\n"));patch.push_str(&format!("@@\n-{a}\n+{b}\n"));}fs::write(root.join("many.rs"),before).unwrap();
    for i in 0..13{fs::write(root.join(format!("f{i}.rs")),"old\n").unwrap();patch.push_str(&format!("*** Update File: f{i}.rs\n@@\n-old\n+new\n"));}patch.push_str("*** End Patch");assert!(patch.len()>24*1024);
    let r=client.call("managed_apply_patch",with(&base,json!({"patch":patch,"request_id":"large-patch"}))).await;assert_eq!(r["status"],"succeeded","{r}");assert_eq!(fs::read_to_string(root.join("many.rs")).unwrap(),after);for i in 0..13{assert_eq!(fs::read(root.join(format!("f{i}.rs"))).unwrap(),b"new\n");}
    let single=client.call("managed_search_files",json!({"path":"many.rs","query":"new_139","scope":"text","limit":5})).await;assert_eq!(single["status"],"succeeded","{single}");assert_eq!(single["search"]["matches"][0]["line"],140);assert_eq!(single["search"]["matches"][0]["path"],"many.rs");
    let directory=client.call("managed_search_files",json!({"path":".","query":"new_139","scope":"text","limit":5})).await;assert_eq!(directory["search"]["matches"],single["search"]["matches"]);
    for path in ["../outside.rs","CON","missing.rs"]{let r=client.rpc("tools/call",json!({"name":"managed_search_files","arguments":{"path":path,"query":"new_139","scope":"text"}}),false).await;assert!(r["isError"]==true||r.to_string().contains("failed"),"{r}");}
    let plan=(0..40).map(|i|json!({"step":format!("Task {i}"),"status":"pending"})).collect::<Vec<_>>();let r=client.call("managed_update_plan",with(&base,json!({"request_id":"large-plan","expected_revision":0,"plan":plan}))).await;assert_eq!(r["plan"]["steps"].as_array().or_else(||r["steps"].as_array()).map(Vec::len),Some(40),"{r}");
    let cmd=if cfg!(windows){"[Console]::Write(('X' * 1048576))"}else{"head -c 1048576 /dev/zero | tr '\\000' X"};
    let mut r=client.call("managed_exec_command",with(&base,json!({"cmd":cmd,"request_id":"large-output","wait_until":"exit","yield_time_ms":5000,"max_output_tokens":262144,"output_window_bytes":1048576}))).await;
    while r["finished"]!=true{r=client.call("managed_get_operation",json!({"operation_id":r["operation_id"],"yield_time_ms":1000,"wait_until":"exit","max_output_tokens":262144,"output_window_bytes":1048576})).await;}
    assert_eq!(r["exit_code"],0,"{r}");assert_eq!(r["output_delta"]["stdout"]["data"].as_str().unwrap().len(),1048576);
    let input="A".repeat(65_536);let cmd=if cfg!(windows){"Write-Output 'READY'; $line=[Console]::ReadLine(); Write-Output $line.Length"}else{"printf 'READY\\n'; IFS= read -r line; printf '%s\\n' \"${#line}\""};
    let r=client.call("managed_exec_command",with(&base,json!({"cmd":cmd,"request_id":"large-stdin","pipe_input":true,"wait_until":"output","yield_time_ms":5000}))).await;
    assert!(r["session_id"].as_i64().is_some(),"{r}");let sid=r["session_id"].clone();
    let mut r=client.call("managed_write_stdin",json!({"session_id":sid,"chars":format!("{input}\n"),"yield_time_ms":5000})).await;
    while r["finished"]!=true{r=client.call("managed_get_operation",json!({"operation_id":sid,"wait_until":"exit","yield_time_ms":1000})).await;}
    assert_eq!(r["exit_code"],0,"{r}");assert!(r["output_delta"]["stdout"]["data"].as_str().unwrap_or("").contains("65536"),"{r}");
    #[cfg(windows)] {let r=client.call("managed_exec_command",json!({"cmd":"Write-Output 'KNOWN'; exit -1","request_id":"negative-exit","wait_until":"exit","yield_time_ms":5000})).await;assert_eq!(r["exit_code"],-1,"{r}");assert_eq!(r["windows_exit_code_hex"],"0xFFFFFFFF");assert_eq!(r["error"]["code"],"process_exit");}
    // Code source beyond former 256 KiB and >256 nested calls on the existing
    // permission-enforced Node route, still using bounded per-frame resources.
    let code=format!("/*{}*/ for(let i=0;i<300;i++)await sleep(0); return 'done';","x".repeat(270*1024));
    let mut r=client.call("managed_exec",json!({"code":code,"yield_time_ms":5000})).await;
    while r["status"]=="running"{r=client.call("managed_wait",json!({"cell_id":r["cell_id"],"yield_time_ms":1000})).await;}
    assert_eq!(r["status"],"completed","{r}");assert!(r["output"].to_string().contains("done"));
    // Three 7 MiB frames cross both the former 6 MiB/frame and 16 MiB/cell
    // ceilings. Oversized display records are omitted, not a cell failure.
    let mut r=client.call("managed_exec",json!({"code":"for(let i=0;i<3;i++)text('z'.repeat(7*1024*1024));return 'bounded completion';","yield_time_ms":5000})).await;
    while r["status"]=="running"{r=client.call("managed_wait",json!({"cell_id":r["cell_id"],"yield_time_ms":1000})).await;}
    assert_eq!(r["status"],"completed","{r}");assert_eq!(r["omitted_output_items"],3);assert_eq!(r["omitted_output_bytes"],21*1024*1024);assert!(r["output"].to_string().contains("bounded completion"));
    server.abort();fs::remove_dir_all(&root).unwrap();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn comparable_limits_queue_follows_owner_timeout_without_replaying_expired(){
    let(s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();let root=target.join(format!("queue-timeout-{}",uuid::Uuid::new_v4()));fs::create_dir(&root).unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();s.fixture_grant_managed_host(&chat,"host").unwrap();s.set_global_shell_timeout(1800).unwrap();s.authorize_synthetic_owner_for_acceptance();
    let task=s.send_user_composed_to(&chat,base["assignment_id"].as_str(),"signed queue timeout",&[],None).unwrap();client.call("managed_read_inbox",json!({})).await;client.accept_fixture(json!({"message_id":task})).await;
    let cmd=if cfg!(windows){"Write-Output 'READY'; [void][Console]::ReadLine()"}else{"printf READY; read line"};let block=client.call("managed_exec_command",json!({"cmd":cmd,"pipe_input":true,"wait_until":"output","yield_time_ms":5000})).await;assert!(block["session_id"].is_number(),"{block}");
    let queued=client.call("managed_exec_command",json!({"cmd":"echo QUEUED_OK","request_id":"long-queue","yield_time_ms":0})).await;assert_eq!(queued["status"],"queued","{queued}");let mid=queued["operation_id"].as_i64().unwrap();
    let expire=client.call("managed_exec_command",json!({"cmd":"echo NEVER_RUN","request_id":"expired-queue","yield_time_ms":0})).await;assert_eq!(expire["status"],"queued");let expired=expire["operation_id"].as_i64().unwrap();
    // Synthetic DB only: advance queued age beyond the old artificial 600s,
    // then force a different receipt's deadline to pass. No authority shifted.
    let deadline=s.fixture_age_queued_receipts(mid,expired).unwrap();assert!(deadline-crate::approval::now() as i64>=1790);
    let _=client.call("managed_write_stdin",json!({"session_id":block["session_id"],"chars":"release\n","yield_time_ms":5000})).await;
    let done=client.call("managed_get_operation",json!({"operation_id":mid,"wait_until":"exit","yield_time_ms":5000})).await;assert_eq!(done["exit_code"],0,"{done}");assert!(done["queued_seconds"].as_f64().unwrap()>=600.);
    let never=client.call("managed_get_operation",json!({"operation_id":expired})).await;assert_eq!(never["status"],"expired","{never}");assert_eq!(never["error"]["code"],"not_run");assert!(never.to_string().contains("no process was started"));assert!(never["process_elapsed_seconds"].is_null());
    server.abort();fs::remove_dir_all(&root).unwrap();
}
