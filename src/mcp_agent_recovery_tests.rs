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
    assert_eq!(old.phase,"reconcile");assert_eq!(old.status(),"Reconnect blocked");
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
