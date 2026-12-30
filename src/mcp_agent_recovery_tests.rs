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

