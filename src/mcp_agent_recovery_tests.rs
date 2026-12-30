use super::*;
use super::managed::lifecycle_http_tests::Client;
use std::path::Path;

async fn open_server(store:&Store)->(String,tokio::task::JoinHandle<()>) {
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url=format!("http://{}/mcp",listener.local_addr().unwrap());
    let store=store.clone();
    let task=tokio::spawn(async move{let _=super::serve(store,listener).await;});
    (url,task)
}
async fn error(c:&mut Client,name:&str,args:Value){assert_eq!(c.rpc("tools/call",json!({"name":name,"arguments":args}),false).await["isError"],true);}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn worker_reconnect_expired_finished_slot_directly_without_confirmation(){
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let (url,server)=open_server(&s).await;
    let mut old=Client::connect_strict(url.clone()).await;
    let conn=old.call("managed_connect",json!({"slot_id":4,"model":"gpt-6.2-sol","agent_name":"/root/synthetic-sol"})).await;
    let aid=conn["agent_ref"].as_str().unwrap();let run=conn["run_id"].as_str().unwrap();
    let chat=s.create_pool_chat("Synthetic completed task",true).unwrap();
    let mid=s.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(aid)),"Synthetic earlier task",&[],None).unwrap();
    let inbox=old.call("managed_read_inbox",json!({})).await;
    let revision=inbox["messages"][0]["revision"].as_i64().unwrap();
    assert_eq!(old.accept_fixture(json!({"message_id":mid})).await["acknowledged"],true);
    let final_reply=old.call("managed_send_message",json!({"kind":"final","jsx":"<Document><Text>Synthetic finished answer</Text></Document>","request_id":"settled-reconnect","reply_to":{"message_id":mid,"revision":revision},"finish_through_message_id":mid})).await;
    assert_eq!(final_reply["assignment_released"],true);
    let before=s.history(&chat).unwrap();
    // Actual old lifecycle error is historical, not a blocking invitation.
    s.lifecycle_test_age_contact(run).unwrap();
    let failed=s.queue_pool_replacement(run,"restore").unwrap();
    let ticket=s.export_pool_session_change(&failed).unwrap();
    s.pool_session_change_feedback(&failed,ticket["change_invitation"].as_str().unwrap(),1,"error",Some("old_host_unknown")).unwrap();
    let mut next=Client::connect_strict(url.clone()).await;
    let snapshot=next.call("managed_admin_action",json!({"action":"snapshot","parameters":{}})).await;
    assert_eq!(snapshot["slot_directory"][3]["worker_connect_ready"],true);
    assert!(snapshot["slot_directory"][3]["worker_connect_blocker"].is_null());
    let fresh=next.call("managed_connect",json!({"slot_id":4,"model":"gpt-6.2-sol","agent_name":"/root/synthetic-sol","agent_ref":aid})).await;
    assert_eq!(fresh["state"],"connected");assert_eq!(fresh["slot"],4);assert_eq!(fresh["agent_name"],"/root/synthetic-sol");
    assert_ne!(fresh["run_id"],run);assert_ne!(fresh["agent_ref"],aid);
    assert!(fresh["assignment_id"].is_null());assert_eq!(fresh["messages"],json!([]));
    assert!(fresh.get("runtime_token").is_none());assert!(fresh.get("agent_credential").is_none());assert!(fresh.get("recovery_request_id").is_none());
    assert!(s.pool_snapshot().unwrap().recovery_requests.is_empty());
    assert!(s.pool_snapshot().unwrap().control.iter().any(|e|e.id==failed&&e.state=="error"));
    error(&mut old,"managed_status",json!({})).await;
    error(&mut next,"managed_read_history",json!({})).await;
    let after=s.history(&chat).unwrap();assert_eq!(before.iter().map(|m|m.id).collect::<Vec<_>>(),after.iter().map(|m|m.id).collect::<Vec<_>>());
    let next_id=fresh["agent_ref"].as_str().unwrap();
    let new_mid=s.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(next_id)),"Synthetic new instruction",&[],None).unwrap();
    let new=next.call("managed_read_inbox",json!({})).await;
    assert_eq!(new["messages"].as_array().unwrap().len(),1);assert_eq!(new["messages"][0]["id"],new_mid);assert_ne!(new_mid,mid);
    assert_eq!(new["messages"][0]["signature_present"],true);
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn worker_reconnect_expired_slot_after_reopen_by_saved_label(){
    let path=std::env::current_dir().unwrap().join("target").join(format!("worker-reconnect-{}.sqlite3",uuid::Uuid::new_v4()));
    let (id,run)={
        let s=Store::open_with_desktop(&path,true).unwrap();
        let (url,server)=open_server(&s).await;
        let mut a=Client::connect_strict(url).await;
        let conn=a.call("managed_connect",json!({"slot_id":4,"model":"gpt-6.2-sol","agent_name":"/root/synthetic-sol"})).await;
        let id=conn["agent_ref"].as_str().unwrap().to_owned();let run=conn["run_id"].as_str().unwrap().to_owned();
        server.abort();let _=server.await;drop(a);drop(s);
        (id,run)
    };
    let s=Store::open_with_desktop(&path,true).unwrap();
    assert_eq!(s.pool_snapshot().unwrap().slots[0].phase,"reconcile");
    let (url,server)=open_server(&s).await;
    let mut next=Client::connect_strict(url).await;
    let fresh=next.call("managed_connect",json!({"agent_name":"/root/synthetic-sol","model":"gpt-6.2-sol"})).await;
    assert_eq!(fresh["slot"],4);assert_ne!(fresh["agent_ref"],id);assert_ne!(fresh["run_id"],run);assert!(fresh["assignment_id"].is_null());
    assert_eq!(fresh["agent_name"],"/root/synthetic-sol");assert!(s.pool_snapshot().unwrap().recovery_requests.is_empty());
    server.abort();let _=server.await;drop(next);drop(s);let _=std::fs::remove_file(path);
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn worker_reconnect_metadata_does_not_take_active_or_unsettled_assignment(){
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();s.authorize_synthetic_owner_for_acceptance();
    let (url,server)=open_server(&s).await;
    let mut old=Client::connect_strict(url.clone()).await;
    let conn=old.call("managed_connect",json!({"slot_id":4,"agent_name":"/root/synthetic-sol"})).await;
    let id=conn["agent_ref"].as_str().unwrap();let run=conn["run_id"].as_str().unwrap();
    let args=json!({"slot_id":4,"agent_name":"/root/synthetic-sol","agent_ref":id});
    let mut foreign=Client::connect_strict(url.clone()).await;
    error(&mut foreign,"managed_connect",args.clone()).await;
    assert_eq!(s.pool_snapshot().unwrap().slots.len(),1);
    let chat=s.create_pool_chat("Synthetic pending queue",true).unwrap();
    let mid=s.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(id)),"Unaccepted queued message",&[],None).unwrap();
    s.lifecycle_test_age_contact(run).unwrap();
    let mut next=Client::connect_strict(url.clone()).await;
    error(&mut next,"managed_connect",args).await;
    assert_eq!(s.pool_snapshot().unwrap().slots.len(),1);
    assert!(!s.history(&chat).unwrap().iter().find(|m|m.id==mid).unwrap().delivered);
    let mut obsolete=Client::connect_strict(url.clone()).await;
    error(&mut obsolete,"managed_connect",json!({"restore":true,"agent_ref":id})).await;
    error(&mut obsolete,"managed_status",json!({})).await;
    assert!(s.pool_snapshot().unwrap().recovery_requests.is_empty());
    let mut anonymous=Client::connect_strict(url).await;
    let fresh=anonymous.call("managed_connect",json!({})).await;assert_eq!(fresh["state"],"connected");assert_eq!(fresh["slot"],1);assert!(fresh.get("agent_credential").is_none());assert!(fresh.get("runtime_token").is_none());
    let schema=anonymous.rpc("tools/list",json!({}),false).await;
    let connect=schema["tools"].as_array().unwrap().iter().find(|t|t["name"]=="managed_connect").unwrap();
    assert!(connect["inputSchema"]["properties"].get("agent_credential").is_none());assert!(connect["inputSchema"]["required"].as_array().is_none_or(|a|a.is_empty()));
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn worker_reconnect_validated_delete_frees_idle_seat_immediately(){
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    let (url,server)=open_server(&s).await;
    let mut old=Client::connect_strict(url.clone()).await;
    let conn=old.call("managed_connect",json!({"slot_id":4})).await;
    old.close().await;
    let mut next=Client::connect_strict(url).await;
    let fresh=next.call("managed_connect",json!({"slot_id":4,"agent_ref":conn["agent_ref"]})).await;
    assert_eq!(fresh["slot"],4);assert_ne!(fresh["agent_ref"],conn["agent_ref"]);assert!(fresh["assignment_id"].is_null());
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn worker_reconnect_connect_wait_cancellation_keeps_same_server_binding(){
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    let (url,server)=open_server(&s).await;
    let mut original=Client::connect_strict(url).await;
    let mut call=original.clone();
    let pending=tokio::spawn(async move{call.call("managed_connect",json!({"slot_id":4,"wait_ms":60000})).await});
    tokio::time::timeout(std::time::Duration::from_secs(3),async{
        loop{if s.pool_snapshot().unwrap().slots.iter().any(|r|r.slot==4&&r.listening){break;}tokio::time::sleep(std::time::Duration::from_millis(10)).await;}
    }).await.unwrap();
    pending.abort();let _=pending.await;
    let state=original.call("managed_status",json!({})).await;
    assert_eq!(state["state"],"available");let snapshot=s.pool_snapshot().unwrap();assert_eq!(snapshot.slots.len(),1);assert_eq!(snapshot.slots[0].slot,4);
    original.close().await;server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn worker_exact_reconnect_after_transport_loss_reports_unfinished_slot_without_fallback(){
    let path=std::env::current_dir().unwrap().join("target").join(format!("worker-exact-reconnect-{}.sqlite3",uuid::Uuid::new_v4()));
    let (id,run,chat,mid)={
        let s=Store::open_with_desktop(&path,true).unwrap();s.authorize_synthetic_owner_for_acceptance();
        let (url,server)=open_server(&s).await;
        let mut old=Client::connect_strict(url).await;
        let conn=old.call("managed_connect",json!({"slot_id":1,"agent_name":"/root/synthetic-sol"})).await;
        let id=conn["agent_ref"].as_str().unwrap().to_owned();let run=conn["run_id"].as_str().unwrap().to_owned();
        let chat=s.create_pool_chat("Unfinished after connection loss",true).unwrap();
        let mid=s.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(&id)),"Pending owner instruction",&[],None).unwrap();
        // Drop the transport and store without claiming completion or gracefully disconnecting.
        server.abort();let _=server.await;drop(old);drop(s);
        (id,run,chat,mid)
    };
    let s=Store::open_with_desktop(&path,true).unwrap();
    let old=s.pool_snapshot().unwrap().slots.into_iter().find(|r|r.slot==1).unwrap();
    assert_eq!(old.phase,"reconcile");assert_eq!(old.status(),"Offline");
    assert_eq!(old.worker_connect_blocker.as_deref(),Some("Previous assignment has unfinished owner messages"));
    let (url,server)=open_server(&s).await;
    let mut other=Client::connect_strict(url.clone()).await;
    let other_conn=other.call("managed_connect",json!({"slot_id":2,"agent_name":"/root/other"})).await;
    let other_chat=s.create_pool_chat("Other chat",false).unwrap();
    s.select_chat_recipient(&other_chat,other_conn["agent_ref"].as_str().unwrap()).unwrap();
    let mut next=Client::connect_strict(url.clone()).await;
    let before=next.call("managed_admin_action",json!({"action":"snapshot","parameters":{}})).await;
    assert_eq!(before["slot_directory"][0]["available"],false);
    assert_eq!(before["slot_directory"][0]["worker_connect_ready"],false);
    assert_eq!(before["slot_directory"][0]["worker_connect_blocker"],old.worker_connect_blocker.unwrap());
    for args in [json!({"slot_id":1}),json!({"agent_ref":id}),json!({"agent_name":"/root/synthetic-sol"}),json!({"slot_id":2})]{
        let failed=next.rpc("tools/call",json!({"name":"managed_connect","arguments":args}),false).await;
        assert_eq!(failed["isError"],true); assert!(failed.to_string().contains("No other slot was selected"),"{failed}");
        assert_eq!(s.pool_snapshot().unwrap().slots.len(),2);
    }
    let rejected=next.call("managed_admin_action",json!({"action":"snapshot","parameters":{}})).await;
    assert_eq!(rejected["agent_identities"],before["agent_identities"],"refused transactions do not leave identities");
    assert_eq!(rejected["local_routes"],before["local_routes"],"refused transactions do not change chat routing");
    let fresh=next.call("managed_connect",json!({})).await;
    assert_eq!(fresh["slot"],3);assert!(fresh["assignment_id"].is_null());
    let after=next.call("managed_admin_action",json!({"action":"snapshot","parameters":{}})).await;
    assert_eq!(after["slot_directory"][0]["runtime"]["run_id"],run);
    assert_eq!(after["slot_directory"][1]["runtime"]["run_id"],other_conn["run_id"]);
    assert!(!s.history(&chat).unwrap().iter().find(|m|m.id==mid).unwrap().delivered);
    assert_eq!(s.chat_recipient_selections().unwrap()[&other_chat],other_conn["agent_ref"].as_str().unwrap());
    server.abort();let _=server.await;drop(other);drop(next);drop(s);let _=std::fs::remove_file(path);
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn worker_restore_race_exact_contact_clears_only_unreserved_same_route(){
    // The restart case captures the completed historical assignment; the
    // same-transport case captures the current free route instead. Both are
    // authenticated; metadata and a foreign session are not continuity.
    for restart in [false,true] {
        let folder=std::env::current_dir().unwrap().join("target").join(format!("worker-restore-race-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).unwrap();let path=folder.join("fixture.sqlite3");
        let mut s=Store::open_with_desktop(&path,true).unwrap();s.authorize_synthetic_owner_for_acceptance();
        let chat=s.create_pool_chat("Restore race fixture",true).unwrap();s.set_project_root(&chat,Some(&folder)).unwrap();s.fixture_grant_managed_host(&chat,"host").unwrap();
        let (mut url,mut server)=open_server(&s).await;
        let mut worker=Client::connect_strict(url.clone()).await;
        let conn=worker.call("managed_connect",json!({"slot_id":1,"model":"gpt-6.2-sol"})).await;
        let run=conn["run_id"].as_str().unwrap();let agent=conn["agent_ref"].as_str().unwrap();
        let mid=s.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(agent)),"First task",&[],None).unwrap();
        let inbox=worker.call("managed_read_inbox",json!({})).await;let rev=inbox["messages"][0]["revision"].as_i64().unwrap();let assignment=inbox["assignment_id"].clone();
        assert_eq!(worker.accept_fixture(json!({"message_id":mid})).await["acknowledged"],true);
        let reply=worker.call("managed_send_message",json!({"kind":"final","jsx":"<Document><Text>First done</Text></Document>","request_id":"race-finished","reply_to":{"message_id":mid,"revision":rev},"finish_through_message_id":mid})).await;
        assert_eq!(reply["assignment_released"],true);
        let previous=worker.retained_transport_fixture();
        if restart {
            server.abort();let _=server.await;drop(worker);drop(s);
            s=Store::open_with_desktop(&path,true).unwrap();s.authorize_synthetic_owner_for_acceptance();
            s.fixture_grant_managed_host(&chat,"host").unwrap();
            (url,server)=open_server(&s).await;worker=Client::connect_strict(url.clone()).await;
            assert_eq!(s.pool_snapshot().unwrap().slots[0].phase,"reconcile");
        }else{s.lifecycle_test_age_contact(run).unwrap();}
        let restore=s.queue_pool_replacement(run,"restore").unwrap();
        assert_eq!(s.pool_snapshot().unwrap().slots[0].replacement_state.as_deref(),Some("pending"));
        let mut foreign=Client::connect_strict(url.clone()).await;
        error(&mut foreign,"managed_connect",json!({"agent_ref":agent,"slot_id":1})).await;
        assert_eq!(s.pool_snapshot().unwrap().slots[0].replacement_state.as_deref(),Some("pending"));
        if restart {
            let resumed=worker.resume_transport_fixture(previous,json!({"agent_ref":agent,"slot_id":1,"model":"gpt-6.2-sol"})).await;
            assert_eq!(resumed["run_id"],run);assert!(resumed["assignment_id"].is_null());assert_eq!(resumed["recovery"]["transport_authenticated"],true);
        }else{assert_eq!(worker.call("managed_status",json!({})).await["state"],"available");}
        let snapshot=s.pool_snapshot().unwrap();assert_eq!(snapshot.slots[0].run_id,run);assert!(!snapshot.slots[0].replacement_in_progress);assert_eq!(snapshot.slots[0].status(),"Available");
        assert!(snapshot.control.iter().any(|e|e.id==restore&&e.state=="confirmed"));
        let fresh=s.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(agent)),"Fresh instruction",&[],None).unwrap();
        let inbox=worker.call("managed_read_inbox",json!({})).await;assert_ne!(inbox["assignment_id"],assignment);assert_eq!(inbox["messages"][0]["id"],fresh);
        assert_eq!(worker.accept_fixture(json!({"message_id":fresh})).await["acknowledged"],true);
        // Live report: Restore captured the already newly assigned task,
        // after a stale snapshot. A real bound MCP call must reconcile it,
        // without changing the new accepted message or assignment.
        s.lifecycle_test_age_contact(run).unwrap();
        let active_restore=s.queue_pool_replacement(run,"restore").unwrap();
        let pending=s.pool_snapshot().unwrap();assert_eq!(pending.slots[0].assignment_id.as_deref(),inbox["assignment_id"].as_str());assert!(pending.slots[0].replacement_in_progress);
        error(&mut foreign,"managed_status",json!({})).await;
        assert!(s.pool_snapshot().unwrap().slots[0].replacement_in_progress);
        let op=worker.call("managed_exec_command",json!({"owner_message_id":fresh,"request_id":"race-fresh-op","cmd":"python -c \"print('fresh route')\""})).await;assert_eq!(op["exit_code"],0);
        let after=s.pool_snapshot().unwrap();assert!(!after.slots[0].replacement_in_progress);
        assert_eq!(after.slots[0].assignment_id.as_deref(),inbox["assignment_id"].as_str());
        assert!(after.control.iter().any(|e|e.id==active_restore&&e.state=="confirmed"));
        // A host-controller accepted change is not the stale pending race.
        s.lifecycle_test_age_contact(run).unwrap();
        let accepted_restore=s.queue_pool_replacement(run,"restore").unwrap();
        let ticket=s.export_pool_session_change(&accepted_restore).unwrap();
        let accepted=s.pool_session_change_feedback(&accepted_restore,ticket["change_invitation"].as_str().unwrap(),1,"accepted",None).unwrap();
        worker.call("managed_status",json!({})).await;
        assert_eq!(s.pool_snapshot().unwrap().slots[0].replacement_state.as_deref(),Some("accepted"));
        s.cancel_pool_session_change(&accepted_restore,accepted["revision"].as_i64().unwrap()).unwrap();
        // A genuine Reset remains open despite authenticated contact.
        let reset=s.queue_pool_replacement(run,"reset").unwrap();worker.call("managed_status",json!({})).await;
        assert!(s.pool_snapshot().unwrap().control.iter().any(|e|e.id==reset&&e.state=="pending"));
        server.abort();let _=server.await;drop(worker);drop(foreign);drop(s);
        // Keep the unique isolated target fixture for inspection.
    }
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn worker_operation_metadata_lists_exact_own_chat_history_without_raw_payload(){
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();s.authorize_synthetic_owner_for_acceptance();
    let root=std::env::current_dir().unwrap().join("target").join(format!("operations-list-{}",uuid::Uuid::new_v4()));std::fs::create_dir(&root).unwrap();std::fs::write(root.join("receipt.txt"),"PRIVATE_FIXTURE_BODY").unwrap();
    let chat=s.create_pool_chat("Operation list fixture",true).unwrap();let other=s.create_pool_chat("Other chat fixture",false).unwrap();
    for id in [&chat,&other]{s.set_project_root(id,Some(&root)).unwrap();s.fixture_grant_managed_host(id,"host").unwrap();}
    let (url,server)=open_server(&s).await;
    let mut a=Client::connect_strict(url.clone()).await;let ar=a.call("managed_connect",json!({"model":"gpt-6.2-sol","slot_id":1})).await;let aid=ar["agent_ref"].as_str().unwrap();
    let mut b=Client::connect_strict(url).await;let br=b.call("managed_connect",json!({"model":"gpt-6.3-astra","slot_id":2})).await;let bid=br["agent_ref"].as_str().unwrap();
    async fn operation(s:&Store,c:&mut Client,chat:&str,identity:&str,label:&str,finish:bool)->(i64,String,i64){
        let msg=s.send_user_to_recipient(chat,Some(crate::store::OutboundRecipient::Identity(identity)),label,&[],None).unwrap();
        let inbox=c.call("managed_read_inbox",json!({})).await;let assignment=inbox["assignment_id"].as_str().unwrap().to_owned();let rev=inbox["messages"][0]["revision"].as_i64().unwrap();
        assert_eq!(c.accept_fixture(json!({"message_id":msg})).await["acknowledged"],true);
        let op=c.call("managed_read_file",json!({"path":"receipt.txt","request_id":format!("read-{label}")})).await;assert_eq!(op["status"],"succeeded");let mid=op["operation_id"].as_i64().unwrap();
        if finish{let final_reply=c.call("managed_send_message",json!({"kind":"final","jsx":"<Document><Text>Fixture done</Text></Document>","request_id":format!("finish-{label}"),"reply_to":{"message_id":msg,"revision":rev},"finish_through_message_id":msg})).await;assert_eq!(final_reply["assignment_released"],true);}
        (mid,assignment,msg)
    }
    let (old,old_assignment,_)=operation(&s,&mut a,&chat,aid,"old-own",true).await;
    let (foreign_chat,_,_)=operation(&s,&mut a,&other,aid,"other-chat",true).await;
    let (foreign_identity,_,_)=operation(&s,&mut b,&chat,bid,"other-worker",true).await;
    let (current,current_assignment,_owner)=operation(&s,&mut a,&chat,aid,"new-own",false).await;
    let result=a.call("managed_list_operations",json!({"limit":1})).await;assert_eq!(result["aggregate"]["count"],2);assert_eq!(result["aggregate"]["counts_by_status"]["succeeded"],2);assert_eq!(result["aggregate"]["last_operation_id"],current);assert_eq!(result["operations"][0]["operation_id"],current);assert_eq!(result["current_assignment_id"],current_assignment);assert_eq!(result["has_more"],true);
    let second=a.call("managed_list_operations",json!({"limit":1,"before_id":result["next_before_id"]})).await;assert_eq!(second["operations"][0]["operation_id"],old);assert_eq!(second["has_more"],false);assert_eq!(second["aggregate"]["count"],2);
    let filtered=a.call("managed_list_operations",json!({"assignment_filter":old_assignment,"status":"succeeded","tool_name":"managed_read_file"})).await;assert_eq!(filtered["operations"].as_array().unwrap().len(),1);assert_eq!(filtered["operations"][0]["operation_id"],old);
    let all=a.call("managed_list_operations",json!({})).await;let ids=all["operations"].as_array().unwrap().iter().map(|x|x["operation_id"].as_i64().unwrap()).collect::<Vec<_>>();assert_eq!(ids,vec![current,old]);assert!(!ids.contains(&foreign_chat)&&!ids.contains(&foreign_identity));
    assert!(!all.to_string().contains("PRIVATE_FIXTURE_BODY")&&!all.to_string().contains("receipt.txt")&&!all.to_string().contains("stdout"));
    let when=all["operations"][0]["created_at_unix"].as_i64().unwrap();let timed=a.call("managed_list_operations",json!({"since_unix":when,"until_unix":when,"tool_name":"managed_read_file","project_root":root.to_string_lossy()})).await;assert!(timed["operations"].as_array().unwrap().iter().any(|x|x["operation_id"]==current));
    error(&mut a,"managed_list_operations",json!({"limit":101})).await;error(&mut a,"managed_list_operations",json!({"since_unix":4,"until_unix":3})).await;
    error(&mut a,"managed_get_operation",json!({"operation_id":old})).await;
    let nested=a.call("managed_exec",json!({"code":"return await tools.list_operations({limit:1,tool_name:'managed_read_file'})","request_id":"list-metadata-cell","yield_time_ms":5000})).await;assert_eq!(nested["status"],"completed","{nested}");assert!(nested.to_string().contains("metadata_only"),"{nested}");
    server.abort();let _=server.await;drop(a);drop(b);drop(s);
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn logical_pass_waits_on_transport_loss_then_resumes_same_id_and_can_stop() {
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let (url,server)=open_server(&s).await;
    let mut old=Client::connect_strict(url.clone()).await;
    let conn=old.call("managed_connect",json!({"slot_id":4})).await;
    let chat=s.create_pool_chat("Logical pass test",true).unwrap();
    let mid=s.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(conn["agent_ref"].as_str().unwrap())),"Signed task", &[],None).unwrap();
    let inbox=old.call("managed_read_inbox",json!({})).await;
    assert_eq!(old.accept_fixture(json!({"message_id":mid})).await["acknowledged"],true);
    let progress=old.call("managed_send_message",json!({"kind":"intermediate","jsx":"<Document><Text>Before interruption</Text></Document>","request_id":"before-wait"})).await;
    let row=progress["message_id"].as_i64().unwrap();
    let first=s.agent_passes_for_rows(&chat,&[row]).unwrap()[&row].clone();
    assert_eq!(first.outcome,"active");
    let previous=old.retained_transport_fixture();
    old.close().await;
    let waiting=s.agent_passes_for_rows(&chat,&[row]).unwrap()[&row].clone();
    assert_eq!(waiting.id,first.id);assert_eq!(waiting.outcome,"waiting");assert!(waiting.ended_ms.is_none());assert!(waiting.paused_since_ms.is_some());
    let mut unrelated=Client::connect_strict(url.clone()).await;
    error(&mut unrelated,"managed_connect",json!({"slot_id":4})).await;
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    let mut resumed=Client::connect_strict(url.clone()).await;
    let next=resumed.resume_transport_fixture(previous,json!({"slot_id":4})).await;
    assert_eq!(next["assignment_id"],inbox["assignment_id"]);assert_eq!(next["run_id"],conn["run_id"]);
    let after=resumed.call("managed_send_message",json!({"kind":"intermediate","jsx":"<Document><Text>After interruption</Text></Document>","request_id":"after-wait"})).await;
    let after_id=after["message_id"].as_i64().unwrap();
    let continued=s.agent_passes_for_rows(&chat,&[row,after_id]).unwrap();
    assert_eq!(continued[&after_id].id,first.id);assert_eq!(continued[&row].outcome,"active");assert!(continued[&row].paused_since_ms.is_none());assert!(continued[&row].paused_total_ms>=30);
    let stopped=resumed.call("managed_disconnect",json!({"disconnect_reason":"stop_turn"})).await;
    assert_eq!(stopped["logical_turn"],"stopped");assert_eq!(stopped["host_stopped"],false);
    assert_eq!(s.agent_passes_for_rows(&chat,&[row]).unwrap()[&row].outcome,"cancelled");
    error(&mut resumed,"managed_status",json!({})).await;
    let mut fresh=Client::connect_strict(url.clone()).await;
    let replacement=fresh.call("managed_connect",json!({"slot_id":4})).await;
    assert_eq!(replacement["slot"],4);assert_ne!(replacement["run_id"],conn["run_id"]);assert_ne!(replacement["assignment_id"],inbox["assignment_id"]);
    assert_eq!(replacement["messages"],json!([]));
    assert!(s.history(&chat).unwrap().iter().any(|m|m.id==mid));
    assert!(s.history(&chat).unwrap().iter().any(|m|m.id==after_id));
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn logical_turn_reports_without_owner_message_but_cannot_grant_effect_authority() {
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
    let (url,server)=open_server(&s).await;
    let mut c=Client::connect_strict(url.clone()).await;let conn=c.call("managed_connect",json!({"slot_id":4})).await;
    let chat=s.create_pool_chat("Owner selected reporting chat",true).unwrap();
    let folder=std::env::current_dir().unwrap().join("target").join(format!("self-plan-effect-{}",uuid::Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();s.authorize_synthetic_owner_for_acceptance();
    s.set_project_root(&chat,Some(&folder)).unwrap();s.fixture_grant_managed_host(&chat,"host").unwrap();
    let a=s.assign_pool_runtime(conn["run_id"].as_str().unwrap(),&chat).unwrap();
    let inbox=c.call("managed_read_inbox",json!({})).await;
    assert_eq!(inbox["assignment_id"],a.id);assert_eq!(inbox["messages"],json!([]));
    let plan_args=json!({"request_id":"self-plan","expected_revision":0,"plan":[{"step":"Inspect context","status":"in_progress"}]});
    let plan=c.call("managed_update_plan",plan_args.clone()).await;
    assert!(plan["plan_id"].is_string(),"{plan}");assert!(plan["owner_message_id"].is_null());assert_eq!(plan["task_state"],"active");
    assert_eq!(c.call("managed_update_plan",plan_args).await["plan_id"],plan["plan_id"]);
    let turn=c.call("managed_start_work",json!({})).await;
    assert!(turn["logical_turn_id"].is_number());assert_eq!(turn["execution_authority"],false);
    assert_eq!(c.call("managed_start_work",json!({})).await["logical_turn_id"],turn["logical_turn_id"]);
    let previous=c.retained_transport_fixture();c.close().await;
    let mut c=Client::connect_strict(url.clone()).await;
    assert_eq!(c.resume_transport_fixture(previous,json!({"slot_id":4})).await["assignment_id"],a.id);
    assert_eq!(c.call("managed_get_plan",json!({})).await["plan_id"],plan["plan_id"]);
    assert_eq!(c.call("managed_start_work",json!({})).await["logical_turn_id"],turn["logical_turn_id"]);
    let updated=c.call("managed_update_plan",json!({"request_id":"self-plan-next","expected_revision":1,"plan":[{"step":"Inspect context","status":"completed"}]})).await;
    assert_eq!(updated["plan_id"],plan["plan_id"]);assert_eq!(updated["revision"],2);
    error(&mut c,"managed_exec_command",json!({"cmd":"Write-Output must-not-run","owner_message_id":updated["plan_id"],"request_id":"plan-is-not-authority"})).await;
    let report=c.call("managed_send_message",json!({"request_id":"self-report","kind":"intermediate","jsx":"<Document><Text>Working under the native host; no owner task supplied.</Text></Document>"})).await;
    let mid=report["message_id"].as_i64().unwrap();
    assert!(s.history(&chat).unwrap().iter().any(|m|m.id==mid&&m.role=="agent"));
    assert!(!s.history(&chat).unwrap().iter().any(|m|m.role=="user"));
    error(&mut c,"managed_exec_command",json!({"cmd":"New-Item forbidden.txt","owner_message_id":mid,"request_id":"not-authorized"})).await;
    assert!(!folder.join("forbidden.txt").exists());
    let final_reply=c.call("managed_send_message",json!({"request_id":"self-final","kind":"final","jsx":"<Document><Text>Reporting done.</Text></Document>"})).await;
    assert_eq!(final_reply["assignment_released"],false);
    assert_eq!(c.call("managed_get_plan",json!({})).await["task_state"],"active");
    let pass=s.agent_passes_for_rows(&chat,&[mid]).unwrap();assert_eq!(pass[&mid].outcome,"completed");assert_eq!(pass[&mid].id,turn["logical_turn_id"].as_i64().unwrap());
    let next=c.call("managed_update_plan",json!({"request_id":"self-plan-new","expected_revision":2,"plan":[{"step":"Next independent report","status":"pending"}]})).await;
    assert_eq!(next["plan_id"],plan["plan_id"]);
    let next_turn=c.call("managed_start_work",json!({})).await;assert_ne!(next_turn["logical_turn_id"],turn["logical_turn_id"]);
    let next_report=c.call("managed_send_message",json!({"request_id":"second-turn-report","kind":"intermediate","jsx":"<Document><Text>Second independent turn.</Text></Document>"})).await["message_id"].as_i64().unwrap();
    let stopped=c.call("managed_disconnect",json!({"disconnect_reason":"stop_turn"})).await;assert_eq!(stopped["logical_turn"],"stopped");
    assert_eq!(s.agent_passes_for_rows(&chat,&[next_report]).unwrap()[&next_report].outcome,"cancelled");
    let mut c=Client::connect_strict(url).await;let fresh=c.call("managed_connect",json!({"slot_id":4})).await;assert_ne!(fresh["assignment_id"],a.id);
    let restored=c.call("managed_get_plan",json!({})).await;assert_eq!(restored["plan_id"],plan["plan_id"]);assert_eq!(restored["task_state"],"active");
    let edit=c.call("managed_update_plan",json!({"request_id":"after-stop","expected_revision":3,"plan":[{"step":"Continue planning","status":"pending"}]})).await;assert_eq!(edit["plan_id"],plan["plan_id"]);
    let cancelled=s.cancel_local_plan(&chat,4).unwrap();assert_eq!(cancelled.revision,5);
    error(&mut c,"managed_update_plan",json!({"request_id":"cancelled-self","expected_revision":5,"plan":[{"step":"Do not revive","status":"pending"}]})).await;
    let replaced=c.call("managed_update_plan",json!({"request_id":"explicit-new-plan","expected_revision":5,"plan_action":"replace","plan":[{"step":"New checklist","status":"completed"}]})).await;assert_ne!(replaced["plan_id"],plan["plan_id"]);
    let done=c.call("managed_update_plan",json!({"request_id":"explicit-complete-plan","expected_revision":6,"plan_action":"complete","plan":[{"step":"New checklist","status":"completed"}]})).await;assert_eq!(done["task_state"],"finished");
    assert!(!s.history(&chat).unwrap().iter().any(|m|m.role=="user"));
    std::fs::remove_dir(&folder).unwrap();
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn deliberate_worker_stop_preserves_running_receipt_then_reconnects_without_replay() {
    let folder=std::env::current_dir().unwrap().join("target").join(format!("worker-stop-effect-{}",uuid::Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();s.authorize_synthetic_owner_for_acceptance();
    let chat=s.create_pool_chat("Stop with running receipt",true).unwrap();s.set_project_root(&chat,Some(&folder)).unwrap();s.fixture_grant_managed_host(&chat,"host").unwrap();
    let (url,server)=open_server(&s).await;let mut c=Client::connect_strict(url.clone()).await;
    let conn=c.call("managed_connect",json!({"slot_id":4})).await;
    let mid=s.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(conn["agent_ref"].as_str().unwrap())),"Harmless synthetic operation",&[],None).unwrap();
    let inbox=c.call("managed_read_inbox",json!({})).await;c.accept_fixture(json!({"message_id":mid})).await;
    let cmd="Write-Output 'READY'; Start-Sleep -Seconds 3; [IO.File]::AppendAllText((Join-Path (Get-Location) 'once.txt'),'once')";
    let op=c.call("managed_exec_command",json!({"cmd":cmd,"owner_message_id":mid,"request_id":"one-effect","wait_until":"output","yield_time_ms":5000})).await;
    assert_eq!(op["execution_phase"],"running","{op}");
    let stop=c.call("managed_disconnect",json!({"disconnect_reason":"stop_turn"})).await;
    assert_eq!(stop["logical_turn"],"stopped");assert_eq!(stop["operations_pending"],true);assert_eq!(stop["host_stopped"],false);
    let mut fresh=Client::connect_strict(url.clone()).await;
    error(&mut fresh,"managed_connect",json!({"slot_id":4})).await;
    // The test waits for the actual recorded local worker completion, not a local-age guess.
    let deadline=tokio::time::Instant::now()+std::time::Duration::from_secs(8);
    loop {
        let snapshot=fresh.call("managed_admin_action",json!({"action":"snapshot","parameters":{}})).await;
        if snapshot["slot_directory"][3]["worker_connect_ready"]==true {break;}
        assert!(tokio::time::Instant::now()<deadline,"{snapshot}");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let next=fresh.call("managed_connect",json!({"slot_id":4})).await;
    assert_ne!(next["assignment_id"],inbox["assignment_id"]);
    assert_eq!(next["messages"],json!([]));
    assert_eq!(std::fs::read_to_string(folder.join("once.txt")).unwrap(),"once");
    error(&mut fresh,"managed_exec_command",json!({"cmd":cmd,"owner_message_id":mid,"request_id":"one-effect"})).await;
    assert_eq!(std::fs::read_to_string(folder.join("once.txt")).unwrap(),"once");
    assert!(s.history(&chat).unwrap().iter().any(|m|Some(m.id)==op["operation_id"].as_i64()));
    server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn durable_goal_http_approved_backlog_next_fallback_refinement_and_receipts(){
    let path=std::env::current_dir().unwrap().join("target").join(format!("goal-fixture-{}.sqlite3",uuid::Uuid::new_v4()));
    let s=Store::open_with_desktop(&path,true).unwrap();s.authorize_synthetic_owner_for_acceptance();
    let (url,server)=open_server(&s).await;
    let mut coord=Client::connect_strict(url.clone()).await;let cc=coord.call("managed_connect",json!({"slot_id":4})).await;
    let mut worker=Client::connect_strict(url.clone()).await;let wc=worker.call("managed_connect",json!({"slot_id":5})).await;
    let chat=s.create_pool_chat("Goal coordinator",true).unwrap();let target=s.create_pool_chat("Goal worker",false).unwrap();
    let folder=std::env::current_dir().unwrap().join("target").join(format!("goal-shell-{}",uuid::Uuid::new_v4()));std::fs::create_dir(&folder).unwrap();s.set_project_root(&target,Some(&folder)).unwrap();s.fixture_grant_managed_host(&target,"host").unwrap();
    let ca=s.assign_pool_runtime(cc["run_id"].as_str().unwrap(),&chat).unwrap();
    let mut wa=s.assign_pool_runtime(wc["run_id"].as_str().unwrap(),&target).unwrap();
    coord.call("managed_read_inbox",json!({})).await;worker.call("managed_read_inbox",json!({})).await;
    s.create_local_goal(&chat,"Complete sixteen harmless fixture stages with recorded evidence").unwrap();
    let mut task:Vec<_>=(0..16).map(|i|json!({"id":format!("T{i}"),"stage":format!("Stage {i}"),"title":format!("Fixture {i}"),"criterion":"Inspect the synthetic result","worker_chat":target,"depends":if i==0{vec![]}else{vec![format!("T{}",i-1)]}})).collect();
    task.push(json!({"id":"reserve","stage":"Stage 1","title":"Approved reserve","criterion":"Equivalent fixture result","worker_chat":target,"depends":["T0"],"fallback_for":"T1"}));
    task.push(json!({"id":"reserve-later","stage":"Stage 1","title":"Later approved reserve","criterion":"Equivalent fallback result","worker_chat":target,"depends":["T0"],"fallback_for":"T1"}));
    let goal_id=s.local_goal(&chat).unwrap().unwrap().id;
    let invoke=|action:&str,mut p:Value|{if action!="status"&&action!="wait"{p["goal_id"]=json!(goal_id);}json!({"action":action,"goal_parameters":p})};
    let draft=coord.call("managed_goal_edit",invoke("propose",json!({"expected_revision":0,"request_id":"draft","tasks":task}))).await;
    assert_eq!(draft["state"],"draft");assert_eq!(draft["ready"],json!([]));
    error(&mut worker,"managed_goal_status",invoke("status",json!({}))).await;
    error(&mut coord,"managed_goal_edit",invoke("claim",json!({"expected_revision":1,"request_id":"premature","task_id":"T0","worker_assignment":wa.id}))).await;
    s.local_goal_action(&chat,&goal_id,1,"approve").unwrap();let mut board=coord.call("managed_goal_status",invoke("status",json!({}))).await;assert_eq!(board["ready"],json!(["T0"]));
    let refine=invoke("refine",json!({"expected_revision":board["revision"],"request_id":"refine","tasks":[{"id":"check0","parent":"T0","stage":"Stage 0","title":"Precheck","criterion":"Fixture precheck","worker_chat":target}]}));
    board=coord.call("managed_goal_edit",refine.clone()).await;assert_eq!(board["ready"],json!(["check0"]));assert_eq!(coord.call("managed_goal_edit",refine).await["revision"],board["revision"]);
    let mut order=board["tasks"].as_array().unwrap().iter().map(|x|x["id"].clone()).collect::<Vec<_>>();order.reverse();let later=order.iter().position(|v|v=="reserve-later").unwrap();let first=order.iter().position(|v|v=="reserve").unwrap();order.swap(later,first);
    board=coord.call("managed_goal_edit",invoke("prioritize",json!({"expected_revision":board["revision"],"request_id":"priority","order":order}))).await;
    let complete=vec!["check0","T0","reserve","T2","T3","T4","T5","T6","T7","T8","T9","T10","T11","T12","T13","T14","T15"];
    for id in complete{
        if id=="reserve"{board=coord.call("managed_goal_edit",invoke("claim",json!({"expected_revision":board["revision"],"request_id":"claim-primary","task_id":"T1","worker_assignment":wa.id}))).await;worker.call("managed_read_inbox",json!({})).await;let blocked=worker.call("managed_goal_control",invoke("report",json!({"expected_revision":board["revision"],"request_id":"blocked-primary","task_id":"T1","status":"blocked","evidence":"Synthetic prerequisite unavailable"}))).await;assert_eq!(blocked["recorded"],true);board=coord.call("managed_goal_status",invoke("status",json!({}))).await;assert_eq!(board["ready"],json!(["reserve"]));}
        assert!(board["ready"].as_array().unwrap().contains(&json!(id)),"{board}");
        board=coord.call("managed_goal_edit",invoke("claim",json!({"expected_revision":board["revision"],"request_id":format!("claim-{id}"),"task_id":id,"worker_assignment":wa.id}))).await;
        if id=="check0"{error(&mut coord,"managed_goal_control",invoke("report",json!({"expected_revision":board["revision"],"request_id":"fake-final","task_id":id,"status":"verified","owner_message_id":9999999,"final_message_id":99999999,"evidence":"Fabricated receipt"}))).await;assert_eq!(coord.call("managed_goal_status",invoke("status",json!({}))).await["revision"],board["revision"]);}
        if id=="check0"{let view=worker.call("managed_goal_status",invoke("status",json!({}))).await;assert_eq!(view["execution_authority"],false);error(&mut worker,"managed_goal_edit",invoke("claim",json!({"expected_revision":view["revision"],"request_id":"worker-claim-denied","task_id":id,"worker_assignment":wa.id}))).await;let progress=worker.call("managed_goal_control",invoke("progress",json!({"expected_revision":view["revision"],"request_id":"worker-progress","task_id":id,"evidence":"Worker context inspected"}))).await;assert_eq!(progress["recorded"],true);board=coord.call("managed_goal_status",invoke("status",json!({}))).await;assert_eq!(board["progress"][id]["evidence"],"Worker context inspected");}
        let msg=s.send_user_composed_to(&target,Some(&wa.id),&format!("Harmless synthetic authorized task {id}"),&[],None).unwrap();worker.call("managed_read_inbox",json!({})).await;worker.accept_fixture(json!({"message_id":msg})).await;
        if id=="check0"{
            let op=worker.call("managed_exec_command",json!({"cmd":"Write-Output 'READY'; Start-Sleep -Seconds 2; Write-Output 'DONE'","owner_message_id":msg,"request_id":"bounded-fixture-effect","wait_until":"output","yield_time_ms":5000})).await;assert_eq!(op["execution_phase"],"running");
            error(&mut coord,"managed_goal_control",invoke("report",json!({"expected_revision":board["revision"],"request_id":"blocked-running","task_id":id,"status":"blocked","evidence":"Cannot mark terminal while real operation is active"}))).await;
            let deadline=tokio::time::Instant::now()+std::time::Duration::from_secs(8);loop{let state=coord.call("managed_goal_status",invoke("status",json!({}))).await;if state["observations"][0]["unsettled"]==0{break;}assert_eq!(state["observations"][0]["next_action"],"reconcile_receipts");assert!(tokio::time::Instant::now()<deadline);tokio::time::sleep(std::time::Duration::from_millis(100)).await;}
        }
        let final_args=json!({"kind":"final","jsx":"<Document><Text>Synthetic result</Text></Document>","request_id":format!("final-{id}"),"finish_through_message_id":msg});
        let fin=if id=="check0"{let before=coord.call("managed_goal_status",invoke("status",json!({}))).await;let mut waiter=coord.clone();let wait=invoke("wait",json!({"cursor":before["cursor"],"wait_ms":5000}));let (observed,fin)=tokio::join!(waiter.call("managed_goal_status",wait),async{tokio::time::sleep(std::time::Duration::from_millis(50)).await;worker.call("managed_send_message",final_args).await});assert_eq!(observed["changed"],true);assert_eq!(observed["observations"][0]["next_action"],"review_terminal_receipt");assert_eq!(observed["observations"][0]["final_receipt"]["final_message_id"],fin["message_id"]);fin}else{worker.call("managed_send_message",final_args).await};
        if id=="check0"{let previous=coord.retained_transport_fixture();coord.close().await;coord=Client::connect_strict(url.clone()).await;assert_eq!(coord.resume_transport_fixture(previous,json!({"slot_id":4})).await["assignment_id"],ca.id);assert_eq!(coord.call("managed_goal_status",invoke("status",json!({}))).await["revision"],board["revision"]);s.local_goal_action(&chat,&goal_id,board["revision"].as_i64().unwrap(),"pause").unwrap();board=coord.call("managed_goal_status",invoke("status",json!({}))).await;assert_eq!(board["ready"],json!([]));s.local_goal_action(&chat,&goal_id,board["revision"].as_i64().unwrap(),"resume").unwrap();board=coord.call("managed_goal_status",invoke("status",json!({}))).await;}
        let observed=coord.call("managed_goal_status",invoke("status",json!({}))).await;
        assert_eq!(observed["observations"][0]["next_action"],"review_terminal_receipt");assert_eq!(observed["observations"][0]["final_receipt"]["final_message_id"],fin["message_id"]);
        let result=invoke("report",json!({"expected_revision":board["revision"],"request_id":format!("verify-{id}"),"task_id":id,"status":"verified","owner_message_id":msg,"final_message_id":fin["message_id"],"evidence":"Independent synthetic fixture reviewed"}));
        board=coord.call("managed_goal_control",result.clone()).await;assert_eq!(coord.call("managed_goal_control",result).await["revision"],board["revision"]);
        if fin["assignment_released"]==true&&id!="T15"{wa=s.assign_pool_runtime(wc["run_id"].as_str().unwrap(),&target).unwrap();}
    }
    assert_eq!(board["state"],"done");assert_eq!(board["acceptance_met"],true);assert_eq!(board["ready"],json!([]));assert_eq!(board["execution_authority"],false);
    std::fs::remove_dir(&folder).unwrap();server.abort();drop(s);let reopened=Store::open_with_desktop(&path,true).unwrap();let g=reopened.local_goal(&chat).unwrap().unwrap();assert_eq!(g.state,"done");assert!(g.done());reopened.create_local_goal(&chat,"Next organizational fixture").unwrap();let next=reopened.local_goal(&chat).unwrap().unwrap();assert_ne!(next.id,g.id);assert!(reopened.local_goal_action(&chat,&g.id,0,"cancel").is_err());assert_eq!(reopened.local_goal(&chat).unwrap().unwrap().state,"draft");
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn one_signed_bounded_goal_advances_real_operations_and_recovers_without_new_owner_message(){
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();let pin=s.authorize_synthetic_owner_for_acceptance();
    let (url,server)=open_server(&s).await;let mut c=Client::connect_strict(url.clone()).await;let conn=c.call("managed_connect",json!({"slot_id":4})).await;let run=conn["run_id"].as_str().unwrap().to_owned();
    let chat=s.create_pool_chat("One signed bounded fixture",true).unwrap();let folder=std::env::current_dir().unwrap().join("target").join(format!("single-goal-fixture-{}",uuid::Uuid::new_v4()));std::fs::create_dir(&folder).unwrap();s.set_project_root(&chat,Some(&folder)).unwrap();s.fixture_grant_managed_host(&chat,"host").unwrap();let a=s.assign_pool_runtime(&run,&chat).unwrap();
    assert_eq!(c.call("managed_read_inbox",json!({})).await["messages"],json!([]));
    // Owner-selected project read operations have their own scope; no new
    // signed message is needed for read-only inspection. No effects grant.
    std::fs::write(folder.join("fixture-input.txt"),b"read-only").unwrap();let inspected=c.call("managed_read_file",json!({"path":"fixture-input.txt","request_id":"ownerless-read"})).await;assert_eq!(inspected["status"],"succeeded");std::fs::remove_file(folder.join("fixture-input.txt")).unwrap();
    let mut observer=Client::connect_strict(url.clone()).await;let snapshot=|_|json!({"action":"snapshot","parameters":{}});
    let turn=c.call("managed_start_work",json!({})).await["logical_turn_id"].as_i64().unwrap();let snap=observer.call("managed_admin_action",snapshot(())).await;
    assert_eq!(snap["counts"]["logical_turns_active"],1);assert_eq!(snap["counts"]["managed_operations_running"],0);assert_eq!(snap["counts"]["working"],0);assert_eq!(snap["slots"][0]["state"],"turn_open");
    let slot=s.pool_snapshot().unwrap().slots.remove(0);assert_eq!(slot.status(),"Work turn open");assert_eq!(slot.transport_observation,"recent_contact");
    s.lifecycle_test_age_contact(&run).unwrap();let stale=observer.call("managed_admin_action",snapshot(())).await;assert_eq!(stale["slots"][0]["state"],"contact_unconfirmed");assert_eq!(stale["slots"][0]["phase"],"connected");assert_eq!(stale["counts"]["connected"],0);assert_eq!(stale["counts"]["logical_turns_active"],1);assert_eq!(stale["host_state_verified"],false);
    let fresh=c.call("managed_status",json!({})).await;assert_eq!(fresh["transport_observation"],"recent_contact");assert_eq!(fresh["logical_turn"]["id"],turn);assert_eq!(fresh["managed_operations_running"],0);assert_eq!(observer.call("managed_admin_action",snapshot(())).await["counts"]["connected"],1);
    let plan=c.call("managed_update_plan",json!({"request_id":"plan-initial","expected_revision":0,"plan":[{"step":"Create A","status":"in_progress"},{"step":"Create B","status":"pending"}]})).await;
    let mut board=c.call("managed_goal_create",json!({"goal_parameters":{"objective":"Create two harmless fixture files and verify exact bytes","request_id":"one-goal","tasks":[{"id":"A","stage":"One","title":"Create A","criterion":"stage-a.txt exactly A","worker_chat":chat},{"id":"B","stage":"Two","title":"Create B","criterion":"stage-b.txt exactly B","worker_chat":chat,"depends":["A"]}]}})).await;assert_eq!(board["logical_turn_id"],turn);let goal=board["id"].clone();
    // The owner supplies one exact bounded instruction; the synthetic pin is
    // independent of the MCP delivery. Verify with the separately built public
    // bundle when provisioned, never read any real device proof.
    let msg=s.send_user_composed_to(&chat,Some(&a.id),"Create only stage-a.txt containing A and stage-b.txt containing B in this selected fixture; verify bytes and report the two stages, then finish.",&[],None).unwrap();let page=c.call("managed_read_inbox",json!({})).await;let item=&page["messages"][0];assert_eq!(item["id"],msg);let rev=item["revision"].as_i64().unwrap();let check=|state:&str|json!({"message_id":msg,"expected_revision":rev,"signature_state":state});let proof=c.call("managed_report_signature_check",check("checking")).await;
    if let Some(bundle)=std::env::var_os("AGENT_CHAT_TEST_REVIEWED_VERIFIER"){use std::{io::Write,process::{Command,Stdio}};let mut route=json!({"device_id":s.device_id(),"app_instance_id":s.instance_id(),"chat_id":chat,"run_id":run,"assignment_id":a.id,"recipient_role":"worker"});route.as_object_mut().unwrap().extend(item["owner_reservation_scope"].as_object().unwrap().clone());let packet=json!({"pin":pin,"packet":{"route":route,"message_id":msg,"revision":rev,"replay_after":{"message_id":0,"revision":0},"payload":{"text":item["text"],"attachments":item["attachments"],"question_answer":item["question_answer"],"image":item["image"]},"proof":proof["proof"]["proof"]}});let mut child=Command::new("node").arg("-e").arg("const fs=require('node:fs'),vm=require('node:vm');const {pin,packet}=JSON.parse(fs.readFileSync(0,'utf8'));const c=vm.createContext({});vm.runInContext(fs.readFileSync(process.argv[1],'utf8'),c);const v=vm.runInContext('Verifier.verifyOwner',c),n=Math.floor(Date.now()/1000);process.exit(v(pin,packet,n)&&!v(pin,{...packet,payload:{...packet.payload,text:'tampered'}},n)&&!v(pin,{...packet,replay_after:{message_id:packet.message_id,revision:packet.revision}},n)?0:2)").arg(bundle).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();child.stdin.take().unwrap().write_all(packet.to_string().as_bytes()).unwrap();assert!(child.wait().unwrap().success());eprintln!("Independent verifier accepted exact synthetic owner message and rejected tamper/replay");}
    assert_eq!(c.call("managed_report_signature_check",check("verified")).await["acknowledged"],true);assert_eq!(c.call("managed_status",json!({})).await["task"]["owner_message_id"],msg);
    let mutation=|action:&str,mut params:Value|{params["goal_id"]=goal.clone();json!({"action":action,"goal_parameters":params})};let status=json!({"action":"status","goal_parameters":{}});
    board=c.call("managed_goal_edit",mutation("claim",json!({"expected_revision":board["revision"],"request_id":"claim-a","task_id":"A","worker_assignment":a.id}))).await;
    let op=c.call("managed_exec_command",json!({"cmd":"Write-Output 'READY'; Start-Sleep -Seconds 2; [IO.File]::WriteAllText((Join-Path (Get-Location) 'stage-a.txt'),'A'); Write-Output 'DONE'","owner_message_id":msg,"request_id":"effect-a","wait_until":"output","yield_time_ms":5000})).await;let op_a=op["operation_id"].as_i64().unwrap();assert_eq!(op["execution_phase"],"running");
    let running=observer.call("managed_admin_action",snapshot(())).await;assert_eq!(running["counts"]["managed_operations_running"],1);assert_eq!(s.pool_snapshot().unwrap().slots[0].managed_operations_running,1);assert_eq!(c.call("managed_status",json!({})).await["managed_operations_running"],1);
    error(&mut c,"managed_goal_control",mutation("report",json!({"expected_revision":board["revision"],"request_id":"early-a","task_id":"A","status":"verified","owner_message_id":msg,"operation_id":op_a,"evidence":"Still running"}))).await;
    let deadline=tokio::time::Instant::now()+std::time::Duration::from_secs(8);loop{let receipt=c.call("managed_get_operation",json!({"operation_id":op_a})).await;if receipt["status"]=="succeeded"{break;}assert!(tokio::time::Instant::now()<deadline);tokio::time::sleep(std::time::Duration::from_millis(100)).await;}
    assert_eq!(std::fs::read(folder.join("stage-a.txt")).unwrap(),b"A");let observed=c.call("managed_goal_status",status.clone()).await;assert_eq!(observed["observations"][0]["next_action"],"review_operation_receipt");assert_eq!(observed["observations"][0]["operation_receipts"][0]["operation_id"],op_a);
    let report_a=mutation("report",json!({"expected_revision":board["revision"],"request_id":"verify-a","task_id":"A","status":"verified","owner_message_id":msg,"operation_id":op_a,"evidence":"Independent byte comparison: A"}));board=c.call("managed_goal_control",report_a.clone()).await;assert_eq!(c.call("managed_goal_control",report_a).await["revision"],board["revision"]);assert_eq!(board["ready"],json!(["B"]));assert_eq!(board["progress"]["A"]["operation_receipt"],op_a);assert!(board["progress"]["A"]["final_message"].is_null());
    c.call("managed_update_plan",json!({"expected_revision":plan["revision"],"request_id":"plan-next","plan":[{"step":"Create A","status":"completed"},{"step":"Create B","status":"in_progress"}]})).await;
    c.call("managed_send_message",json!({"kind":"intermediate","jsx":"<Document><Text>Stage A verified.</Text></Document>","request_id":"stage-a-report"})).await;
    let old=c.retained_transport_fixture();c.close().await;let mut c=Client::connect_strict(url.clone()).await;let recovery=c.resume_transport_fixture(old,json!({"slot_id":4})).await;assert_eq!(recovery["assignment_id"],a.id);assert_eq!(recovery["recovery"]["transport_authenticated"],true);assert_eq!(c.call("managed_status",json!({})).await["task"]["owner_message_id"],msg);assert_eq!(c.call("managed_get_operation",json!({"operation_id":op_a})).await["operation_id"],op_a);assert_eq!(c.call("managed_start_work",json!({})).await["logical_turn_id"],turn);
    board=c.call("managed_goal_control",mutation("start_next",json!({"expected_revision":board["revision"],"request_id":"resume-next-stage"}))).await;assert_eq!(board["logical_turn_id"],turn);board=c.call("managed_goal_edit",mutation("claim",json!({"expected_revision":board["revision"],"request_id":"claim-b","task_id":"B","worker_assignment":a.id}))).await;
    error(&mut c,"managed_goal_control",mutation("report",json!({"expected_revision":board["revision"],"request_id":"reuse-a","task_id":"B","status":"verified","owner_message_id":msg,"operation_id":op_a,"evidence":"Old stage receipt"}))).await;
    let op=c.call("managed_exec_command",json!({"cmd":"[IO.File]::WriteAllText((Join-Path (Get-Location) 'stage-b.txt'),'B')","owner_message_id":msg,"request_id":"effect-b"})).await;let op_b=op["operation_id"].as_i64().unwrap();assert_ne!(op_a,op_b);assert_eq!(op["exit_code"],0);assert_eq!(std::fs::read(folder.join("stage-b.txt")).unwrap(),b"B");
    error(&mut c,"managed_goal_control",mutation("report",json!({"expected_revision":board["revision"],"request_id":"wrong-owner","task_id":"B","status":"verified","owner_message_id":msg+1,"operation_id":op_b,"evidence":"Wrong owner binding"}))).await;
    board=c.call("managed_goal_control",mutation("report",json!({"expected_revision":board["revision"],"request_id":"verify-b","task_id":"B","status":"verified","owner_message_id":msg,"operation_id":op_b,"evidence":"Independent byte comparison: B"}))).await;assert_eq!(board["state"],"done");assert_eq!(board["acceptance_met"],true);assert_eq!(board["execution_authority"],false);assert_eq!(s.history(&chat).unwrap().iter().filter(|m|m.role=="user").count(),1);assert_eq!(s.history(&chat).unwrap().iter().filter(|m|m.role=="tool").count(),3);
    c.call("managed_update_plan",json!({"expected_revision":2,"request_id":"plan-complete","plan_action":"complete","plan":[{"step":"Create A","status":"completed"},{"step":"Create B","status":"completed"}]})).await;
    let final_reply=c.call("managed_send_message",json!({"kind":"final","jsx":"<Document><Text>Both fixture files verified.</Text></Document>","request_id":"one-owner-final","finish_through_message_id":msg})).await;assert_eq!(final_reply["finished_through_message_id"],msg);assert_eq!(final_reply["assignment_released"],false,"manual assigned chat stays attached after task completion");assert_eq!(s.agent_passes_for_rows(&chat,&[op_a,op_b]).unwrap()[&op_a].id,turn);assert_eq!(s.agent_passes_for_rows(&chat,&[op_a,op_b]).unwrap()[&op_b].outcome,"completed");
    let finished=c.call("managed_status",json!({})).await;assert_eq!(finished["task"]["state"],"settled");assert_eq!(finished["assignment"]["id"],a.id);let next_turn=c.call("managed_start_work",json!({})).await;assert_ne!(next_turn["logical_turn_id"],turn);error(&mut c,"managed_exec_command",json!({"cmd":"Write-Output must-not-run","owner_message_id":msg,"request_id":"old-authority"})).await;
    assert_eq!(s.history(&chat).unwrap().iter().filter(|m|m.role=="tool").count(),3);eprintln!("Single owner instruction, 2 admitted and verified actual managed operations, same exact continued assignment/turn, idempotent and final settled; new turn cannot reuse settled authority");
    std::fs::remove_file(folder.join("stage-a.txt")).unwrap();std::fs::remove_file(folder.join("stage-b.txt")).unwrap();std::fs::remove_dir(&folder).unwrap();server.abort();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn goal_model_created_turns_current_task_and_requested_resume_without_owner_message(){
    let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();s.authorize_synthetic_owner_for_acceptance();
    let (url,server)=open_server(&s).await;let mut c=Client::connect_strict(url.clone()).await;let conn=c.call("managed_connect",json!({"slot_id":4})).await;
    let chat=s.create_pool_chat("Self-organizer",true).unwrap();let foreign=s.create_pool_chat("Other chat",false).unwrap();let a=s.assign_pool_runtime(conn["run_id"].as_str().unwrap(),&chat).unwrap();c.call("managed_read_inbox",json!({})).await;
    let tasks=json!([{"id":"one","stage":"One","title":"First fixture","criterion":"Reviewed first report","worker_chat":chat},{"id":"two","stage":"Two","title":"Second fixture","criterion":"Reviewed second report","worker_chat":chat,"depends":["one"]}]);
    let create=json!({"goal_parameters":{"request_id":"create-self","objective":"Two harmless self-initiated reports","tasks":tasks}});
    let mut board=c.call("managed_goal_create",create.clone()).await;let goal_id=board["id"].clone();let first_turn=board["logical_turn_id"].as_i64().unwrap();assert_eq!(board["state"],"active");assert_eq!(board["created_by"],"agent");assert!(board["approved_revision"].is_null());assert_eq!(board["execution_authority"],false);assert_eq!(c.call("managed_goal_create",create).await["logical_turn_id"],first_turn);
    let change=|action:&str,rev:Value,request:&str,extra:Value|{let mut p=json!({"goal_id":goal_id,"expected_revision":rev,"request_id":request});if let Some(obj)=extra.as_object(){for(k,v)in obj{p[k]=v.clone();}}json!({"action":action,"goal_parameters":p})};
    error(&mut c,"managed_goal_current_task",json!({"goal_parameters":{"chat_id":foreign}})).await;
    board=c.call("managed_goal_edit",change("claim",board["revision"].clone(),"claim-one",json!({"task_id":"one","worker_assignment":a.id}))).await;
    let current=c.call("managed_goal_current_task",json!({"goal_parameters":{}})).await;assert_eq!(current["current_tasks"][0]["task"]["id"],"one");assert_eq!(current["route"]["assignment_id"],a.id);
    let fin=c.call("managed_send_message",json!({"kind":"final","jsx":"<Document><Text>First independent result.</Text></Document>","request_id":"self-one"})).await;
    let status=c.call("managed_goal_status",json!({"action":"status","goal_parameters":{}})).await;assert_eq!(status["observations"][0]["final_receipt"]["final_message_id"],fin["message_id"]);assert!(status["observations"][0]["final_receipt"]["owner_message_id"].is_null());
    board=c.call("managed_goal_control",change("report",board["revision"].clone(),"verify-one",json!({"task_id":"one","status":"verified","final_message_id":fin["message_id"],"evidence":"Independently reviewed the first self-started report"}))).await;assert_eq!(board["ready"],json!(["two"]));assert!(s.history(&chat).unwrap().iter().all(|m|m.role!="user"));
    s.local_goal_action(&chat,goal_id.as_str().unwrap(),board["revision"].as_i64().unwrap(),"request_next").unwrap();board=c.call("managed_goal_status",json!({"action":"status","goal_parameters":{}})).await;assert_eq!(board["resume_request"]["state"],"requested");
    // Owner request records intent only; the authenticated live model starts the next logical turn.
    let previous=c.retained_transport_fixture();c.close().await;let mut c=Client::connect_strict(url.clone()).await;assert_eq!(c.resume_transport_fixture(previous,json!({"slot_id":4})).await["assignment_id"],a.id);
    let start=change("start_next",board["revision"].clone(),"start-next",json!({}));board=c.call("managed_goal_control",start.clone()).await;let second_turn=board["logical_turn_id"].as_i64().unwrap();assert_ne!(first_turn,second_turn);assert_eq!(board["resume_request"]["state"],"local_turn_started");assert_eq!(c.call("managed_goal_control",start).await["logical_turn_id"],second_turn);
    board=c.call("managed_goal_control",change("pause",board["revision"].clone(),"pause",json!({}))).await;assert_eq!(board["state"],"paused");board=c.call("managed_goal_control",change("stop",board["revision"].clone(),"stop",json!({}))).await;assert_eq!(board["state"],"stopped");board=c.call("managed_goal_control",change("resume",board["revision"].clone(),"resume",json!({}))).await;assert_eq!(board["state"],"active");assert_eq!(board["logical_turn_id"],second_turn);
    board=c.call("managed_goal_edit",change("claim",board["revision"].clone(),"claim-two",json!({"task_id":"two","worker_assignment":a.id}))).await;let fin=c.call("managed_send_message",json!({"kind":"final","jsx":"<Document><Text>Second independent result.</Text></Document>","request_id":"self-two"})).await;
    board=c.call("managed_goal_control",change("report",board["revision"].clone(),"verify-two",json!({"task_id":"two","status":"verified","final_message_id":fin["message_id"],"evidence":"Independently reviewed the second self-started report"}))).await;assert_eq!(board["state"],"done");assert_eq!(board["acceptance_met"],true);assert!(s.history(&chat).unwrap().iter().all(|m|m.role!="user"));
    let cross=c.call("managed_goal_create",json!({"goal_parameters":{"request_id":"cross-draft","objective":"Additional participant draft","tasks":[{"id":"cross","stage":"Cross","title":"Proposed","criterion":"Reviewed","worker_chat":foreign}]}})).await;assert_eq!(cross["state"],"draft");assert_eq!(cross["owner_approval_required_for_other_chats"],true);error(&mut c,"managed_goal_control",json!({"action":"activate","goal_parameters":{"goal_id":cross["id"],"expected_revision":cross["revision"],"request_id":"cross-activate"}})).await;
    server.abort();
}
