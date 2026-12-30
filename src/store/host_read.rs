//! Read-only, short-lived Dot capability minted only by an explicit desktop handoff.
use super::{Connection,OptionalExtension,Result,Store,err,params};
use serde_json::{Value,json};

const TTL_SECONDS:i64=900;
const MAX_PAGE:i64=16;
const MAX_TEXT:usize=2048;
const PREFIX:&str="ac_read_v1_";
const DENIED:&str="Invalid, expired, or inactive host read capability";

fn token_hash(token:&str)->String{
    crate::approval::b64(&crate::approval::hash(format!("agent-chat/host-read/v1\0{token}").as_bytes()))
}

fn public_text(bytes:&[u8])->(String,bool){
    let mut end=bytes.len().min(MAX_TEXT);
    while end<bytes.len() && bytes[end]&0xc0 == 0x80 {end-=1;}
    let mut raw=String::from_utf8_lossy(&bytes[..end]).into_owned();
    raw.retain(|c| !c.is_control()||matches!(c,'\n'|'\t'));
    let mut redacted=false;
    let text=raw.split_inclusive('\n').map(|line|{
        let lower=line.to_ascii_lowercase();
        let credential=lower.contains(PREFIX)||lower.contains("authorization: bearer ")
            ||["setup_invitation","controller_token","runtime_token","host_read_token","change_invitation","invitation"]
            .iter().any(|key|lower.contains(&format!("\"{key}\""))||lower.starts_with(&format!("{key}:"))||lower.starts_with(&format!("{key}=")));
        if credential || lower.trim_start().starts_with("local path:") {
            redacted=true;
            if line.ends_with('\n') {"[private handoff or local attachment metadata omitted]\n"}
            else {"[private handoff or local attachment metadata omitted]"}
        } else {line}
    }).collect();
    (text,end<bytes.len()||redacted)
}

impl Store{
    pub(super) fn init_host_read(db:&Connection)->Result<()> {
        // Both normal exit and restart revoke this extra read path. Retain
        // neither the previous hash nor any bearer plaintext across a restart.
        db.execute_batch("CREATE TABLE IF NOT EXISTS pool_host_read(
            token_hash TEXT PRIMARY KEY,chat TEXT NOT NULL REFERENCES pool_chats(id) ON DELETE CASCADE,
            expires_at INTEGER NOT NULL);
            CREATE TRIGGER IF NOT EXISTS pool_host_read_archive_revoke AFTER UPDATE OF archived ON pool_chats
            WHEN NEW.archived=1 BEGIN DELETE FROM pool_host_read WHERE chat=NEW.id; END;
            DELETE FROM pool_host_read;").map_err(err)
    }

    /// The caller must be an owner-only desktop handoff path. Write the grant
    /// in the same transaction that assembles that particular private export.
    pub(super) fn mint_owner_host_read_in(db:&Connection,chat:Option<&str>)->Result<Option<Value>>{
        let Some(chat)=chat else{return Ok(None);};
        let active=db.query_row("SELECT EXISTS(SELECT 1 FROM pool_chats c WHERE c.id=?1 AND c.archived=0
            AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=c.id))",[chat],|r|r.get::<_,bool>(0)).map_err(err)?;
        if !active{return Ok(None);}
        let token=format!("{PREFIX}{}",crate::approval::nonce()?);
        let expires_at=(crate::approval::now() as i64)+TTL_SECONDS;
        db.execute("DELETE FROM pool_host_read WHERE expires_at<=unixepoch()",[]).map_err(err)?;
        db.execute("INSERT INTO pool_host_read(token_hash,chat,expires_at) VALUES(?1,?2,?3)",
            params![token_hash(&token),chat,expires_at]).map_err(err)?;
        Ok(Some(json!({"host_read_token":token,"chat_id":chat,"expires_at":expires_at,
            "scope":{"snapshot":"device_local_readiness_only","history":"selected_chat_public_transcript_only"},
            "read_only":true,"revoked_on_app_restart":true})))
    }

    pub(crate) fn host_handoff_read(&self,token:&str,action:&str,chat:Option<&str>,before:Option<i64>,limit:Option<i64>)->Result<Value>{
        self.require_app_running()?;
        if token.len()!=PREFIX.len()+43 || !token.starts_with(PREFIX){return Err(DENIED.into());}
        let mut db=self.0.lock().unwrap();
        let tx=db.transaction().map_err(err)?;
        let grant=tx.query_row("SELECT g.chat,g.expires_at FROM pool_host_read g JOIN pool_chats c ON c.id=g.chat
            WHERE g.token_hash=?1 AND g.expires_at>unixepoch() AND c.archived=0
            AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=c.id)",
            [token_hash(token)],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?)))
            .optional().map_err(err)?.ok_or(DENIED)?;
        let response=Self::scoped_host_read_in(&tx,grant,action,chat,before,limit)?;
        tx.commit().map_err(err)?;
        Ok(response)
    }

    pub(super) fn public_snapshot_in(tx:&Connection)->Result<Value>{
        let mut stmt=tx.prepare("SELECT r.slot,r.model,r.role,r.phase,
            CASE WHEN r.phase='connected' AND r.lease_expires_at>unixepoch()
                AND r.last_seen>=unixepoch()-?1 THEN 1 ELSE 0 END,
            a.id IS NOT NULL,coalesce(w.state='working',0),r.last_seen,r.lease_expires_at,unixepoch(),
            (SELECT CASE WHEN i.paused_since_ms IS NULL THEN 'active' ELSE 'waiting' END FROM agent_passes p LEFT JOIN agent_pass_interruptions i ON i.pass_id=p.id WHERE p.assignment=a.id AND p.run=r.id AND p.ended_ms IS NULL),
            (SELECT count(*) FROM pool_message_origin o JOIN proxy_calls pc ON pc.message_id=o.message_id WHERE o.run_id=r.id AND o.assignment_id=a.id AND pc.status='running')
          FROM pool_runs r LEFT JOIN pool_assignments a ON a.run_id=r.id AND a.ended_at IS NULL
          LEFT JOIN pool_worker_idle w ON w.run_id=r.id
          WHERE r.phase IN ('pending','accepted','connected','reconcile')
          ORDER BY r.slot LIMIT ?2").map_err(err)?;
        let slots=stmt.query_map(params![crate::pool::HEARTBEAT_SECONDS,crate::pool::SLOT_COUNT],|r|{
            let model:String=r.get(1)?;
            let phase:String=r.get(3)?;
            let connected:bool=r.get(4)?;
            let inbox:bool=r.get(5)?;
            let working=connected&&inbox&&r.get::<_,bool>(6)?;
            let seen:Option<i64>=r.get(7)?;let expires:Option<i64>=r.get(8)?;let now:i64=r.get(9)?;
            let turn:Option<String>=r.get(10)?;let running:i64=r.get(11)?;
            let transport=crate::pool::transport_observation(&phase,seen,expires,now);
            let readiness=if connected{if inbox{"assigned"}else{"available"}}
                else if matches!(phase.as_str(),"pending"|"accepted"){"starting"}else{"offline_or_unconfirmed"};
            let state=if connected{if working{"working"}else if turn.as_deref()==Some("active"){"turn_open"}else if turn.as_deref()==Some("waiting"){"turn_waiting"}else if inbox{"connected_idle"}else{"no_inbox"}}
                else if matches!(phase.as_str(),"pending"|"accepted"){"reserved"}
                else if transport=="contact_stale"{"contact_unconfirmed"}
                else{"reconcile"};
            let model=crate::pool::MODELS.iter().find(|(id,_)|*id==model.as_str()).map_or("unknown",|(id,_)|*id);
            Ok(json!({"slot":r.get::<_,i64>(0)?,"model":model,"role":r.get::<_,String>(2)?,"phase":phase,
                "connected":connected,"has_inbox":connected&&inbox,"working":working,"readiness":readiness,
                "state":state,"transport_observation":transport,"last_contact_age_seconds":seen.map(|at|now.saturating_sub(at).max(0)),
                "logical_turn_state":turn,"managed_operations_running":running}))
        }).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        let ready=slots.iter().filter(|s|s["readiness"]=="available").count();
        let connected=slots.iter().filter(|s|s["connected"]==true).count();
        let assigned=slots.iter().filter(|s|s["has_inbox"]==true).count();
        let working=slots.iter().filter(|s|s["working"]==true).count();
        let logical_turns_open=slots.iter().filter(|s|s["logical_turn_state"].is_string()).count();
        let logical_turns_active=slots.iter().filter(|s|s["logical_turn_state"]=="active").count();
        let managed_operations_running=slots.iter().filter_map(|s|s["managed_operations_running"].as_i64()).sum::<i64>();
        let slots_with_running_operations=slots.iter().filter(|s|s["managed_operations_running"].as_i64().is_some_and(|n|n>0)).count();
        let contact_unconfirmed=slots.iter().filter(|s|s["transport_observation"]=="contact_stale").count();
        let available_slots=(crate::pool::SLOT_COUNT as usize).saturating_sub(slots.len());
        Ok(json!({"view":"device_local_readiness","slot_count":crate::pool::SLOT_COUNT,
            "counts":{"occupied":slots.len(),"available":ready,"available_agents":ready,"available_slots":available_slots,
                "connected":connected,"assigned":assigned,"working":working,"logical_turns_open":logical_turns_open,"logical_turns_active":logical_turns_active,
                "managed_operations_running":managed_operations_running,"slots_with_running_operations":slots_with_running_operations,"contact_unconfirmed":contact_unconfirmed},"slots":slots,
            "stale_after_seconds":crate::pool::HEARTBEAT_SECONDS,"connected_means_recent_local_contact":true,"working_is_local_task_state":true,"host_state_verified":false}))
    }

    pub(super) fn public_history_in(tx:&Connection,chat:&str,before:Option<i64>,limit:Option<i64>)->Result<Value>{
        let cap=limit.unwrap_or(8);
        if !(1..=MAX_PAGE).contains(&cap)||before.is_some_and(|id|id<1){return Err("Use a positive before_id and a page size from 1 to 16".into());}
        let mut stmt=tx.prepare("SELECT m.id,m.role,substr(CAST(m.text AS BLOB),1,?4),k.kind,o.source,
                          length(CAST(m.text AS BLOB))>?5
            FROM messages m LEFT JOIN pool_message_origin o ON o.message_id=m.id
            LEFT JOIN message_kinds k ON k.message_id=m.id LEFT JOIN inbox_entries e ON e.message_id=m.id
            WHERE m.agent=?1 AND m.id<?2 AND m.role IN ('user','agent')
            AND (e.kind IS NULL OR e.kind IN ('message','dot'))
            AND NOT EXISTS(SELECT 1 FROM message_images i WHERE i.message_id=m.id)
            ORDER BY m.id DESC LIMIT ?3").map_err(err)?;
        let mut rows=stmt.query(params![chat,before.unwrap_or(i64::MAX),cap+1,MAX_TEXT as i64+4,MAX_TEXT as i64]).map_err(err)?;
        let mut messages=Vec::new();
        let mut cursor=None;
        let mut more=false;
        while let Some(row)=rows.next().map_err(err)?{
            if messages.len()==cap as usize{more=true;break;}
            let id=row.get::<_,i64>(0).map_err(err)?;
            let role=row.get::<_,String>(1).map_err(err)?;
            let raw=row.get::<_,Vec<u8>>(2).map_err(err)?;
            let kind=row.get::<_,Option<String>>(3).map_err(err)?;
            let source=row.get::<_,Option<String>>(4).map_err(err)?;
            let cropped=row.get::<_,bool>(5).map_err(err)?;
            let (text,trimmed)=public_text(&raw);
            let author=if source.as_deref()==Some("dot"){"dot"}else if role=="user"{"owner"}else{"agent"};
            messages.push(json!({"id":id,"author":author,
                "kind":if kind.as_deref()==Some("intermediate"){"intermediate"}else{"message"},
                "text":text,"omitted_or_truncated":cropped||trimmed}));
            cursor=Some(id);
        }
        Ok(json!({"view":"chat_public_transcript","chat_id":chat,"messages":messages,
            "next_before_id":if more{cursor}else{None},"has_more":more}))
    }

    pub(super) fn scoped_host_read_in(tx:&Connection,grant:(String,i64),action:&str,chat:Option<&str>,before:Option<i64>,limit:Option<i64>)->Result<Value>{
        Ok(match action{
            "snapshot" if chat.is_none()&&before.is_none()&&limit.is_none()=>{
                let mut view=Self::public_snapshot_in(tx)?;
                view["expires_at"]=json!(grant.1);
                view
            }
            "history" if chat==Some(grant.0.as_str())=>{
                let mut view=Self::public_history_in(tx,&grant.0,before,limit)?;
                view["expires_at"]=json!(grant.1);
                view
            }
            "history"=>return Err(DENIED.into()),
            _=>return Err("Invalid host-read action or arguments".into())
        })
    }
}


#[cfg(test)]
mod tests{
    use super::*;
    use std::path::{Path,PathBuf};
    fn mint(s:&Store,chat:Option<&str>)->Option<Value>{
        let mut db=s.0.lock().unwrap();
        let tx=db.transaction().unwrap();
        let grant=Store::mint_owner_host_read_in(&tx,chat).unwrap();
        tx.commit().unwrap();
        grant
    }
    fn token(v:&Value)->&str{v["host_read_token"].as_str().unwrap()}

    #[test]
    fn host_read_exact_history_paginates_without_private_metadata(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let a=s.create_pool_chat("Owner test scope",false).unwrap();
        let b=s.create_pool_chat("Different private title sentinel",false).unwrap();
        let run=uuid::Uuid::new_v4().to_string();
        s.queue_pool_launch(&run,Some(&b),None,"gpt-6.2-sol","worker",20).unwrap();
        assert!(mint(&s,None).is_none());
        let keys=mint(&s,Some(&a)).unwrap();
        let secret=token(&keys);
        let fake=format!("{PREFIX}{}",crate::approval::nonce().unwrap());
        for attempt in [run.as_str(),fake.as_str(),&format!("{}x",secret)]{
            assert!(s.host_handoff_read(attempt,"snapshot",None,None,None).is_err());
        }
        let worker_invite=s.pool_handoff(&run).unwrap();
        assert!(s.host_handoff_read(worker_invite["invitation"].as_str().unwrap(),"snapshot",None,None,None).is_err());
        let broad=s.pool_controller_invitation().unwrap();
        let paired=s.pair_pool_controller(broad["setup_invitation"].as_str().unwrap()).unwrap();
        assert!(s.host_handoff_read(paired["controller_token"].as_str().unwrap(),"snapshot",None,None,None).is_err());
        assert!(s.host_handoff_read(secret,"snapshot",Some(&a),None,None).is_err());
        assert!(s.host_handoff_read(secret,"history",Some(&b),None,None).is_err());
        assert!(s.host_handoff_read(secret,"history",Some(&a),None,Some(17)).is_err());

        let unicode="x".repeat(MAX_TEXT-1)+"\u{1f600}";
        let (first,second,third)={let db=s.0.lock().unwrap();
            let first=Store::append(&db,&a,"user","The first public message","public-first").unwrap();
            Store::append(&db,&a,"tool","PRIVATE_TOOL_SENTINEL","tool").unwrap();
            Store::append(&db,&b,"user","PRIVATE_OTHER_CHAT_SENTINEL","private").unwrap();
            let second=Store::append(&db,&a,"agent",&unicode,"public-long").unwrap();
            let third=Store::append(&db,&a,"user",&format!("Fixture prose\n\"host_read_token\":\"{secret}\""),"public-redaction").unwrap();
            (first,second,third)
        };
        let page=s.host_handoff_read(secret,"history",Some(&a),None,Some(2)).unwrap();
        let rows=page["messages"].as_array().unwrap();
        assert_eq!(rows.len(),2);
        assert_eq!(rows[0]["id"],third);
        assert_eq!(rows[1]["id"],second);
        assert_eq!(rows[1]["text"].as_str().unwrap().len(),MAX_TEXT-1);
        assert_eq!(rows[1]["omitted_or_truncated"],true);
        assert_eq!(page["next_before_id"],second);
        let rest=s.host_handoff_read(secret,"history",Some(&a),Some(second),Some(2)).unwrap();
        assert_eq!(rest["messages"].as_array().unwrap().len(),1);
        assert_eq!(rest["messages"][0]["id"],first);
        assert_eq!(rest["has_more"],false);
        for view in [&page,&rest]{
            let text=view.to_string();
            assert!(!text.contains("PRIVATE_TOOL_SENTINEL")&&!text.contains("PRIVATE_OTHER_CHAT_SENTINEL")&&!text.contains(secret));
        }
        let snap=s.host_handoff_read(secret,"snapshot",None,None,None).unwrap();
        assert_eq!(snap["counts"]["occupied"],1);
        assert_eq!(snap["slots"][0]["readiness"],"starting");
        for private in [a.as_str(),b.as_str(),run.as_str(),secret,"Different private title sentinel"]{
            assert!(!snap.to_string().contains(private));
        }
        assert_eq!(snap["host_state_verified"],false);
        s.archive_pool_chat(&a,true).unwrap();
        s.archive_pool_chat(&a,false).unwrap();
        assert!(s.host_handoff_read(secret,"history",Some(&a),None,None).is_err(),"an archived grant must not revive");
        let expired=mint(&s,Some(&a)).unwrap();
        s.0.lock().unwrap().execute("UPDATE pool_host_read SET expires_at=unixepoch()-1",[]).unwrap();
        assert!(s.host_handoff_read(token(&expired),"snapshot",None,None,None).is_err());
    }

    #[test]
    fn host_read_snapshot_distinguishes_retained_offline_and_connected_states(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let scoped=s.create_pool_chat("Snapshot proof scope",false).unwrap();
        let held=s.create_pool_chat("Held without active host",false).unwrap();
        let active=s.create_pool_chat("Active runtime",false).unwrap();
        let recon=s.create_pool_chat("Needs reconciliation",false).unwrap();
        let old=s.create_pool_chat("Released history",false).unwrap();
        let new_run=|chat:&str|{
            let run=uuid::Uuid::new_v4().to_string();
            s.queue_pool_launch(&run,Some(chat),None,"gpt-6.3-astra","worker",20).unwrap();
            run
        };
        let reserved=new_run(&held);
        let current=new_run(&active);
        let waiting=new_run(&recon);
        let prior=new_run(&old);
        {
            // Deterministic local seat states only, no real host or inference.
            let db=s.0.lock().unwrap();
            db.execute("UPDATE pool_runs SET phase='reconcile' WHERE id=?1",[&waiting]).unwrap();
            db.execute("UPDATE pool_runs SET phase='disconnected' WHERE id=?1",[&prior]).unwrap();
        }
        let capability=mint(&s,Some(&scoped)).unwrap();
        let secret=token(&capability);
        let snapshot=||s.host_handoff_read(secret,"snapshot",None,None,None).unwrap();
        let count=|snap:&Value,key:&str|snap["counts"][key].as_i64().unwrap();
        let state_count=|snap:&Value,state:&str|snap["slots"].as_array().unwrap().iter().filter(|slot|slot["state"]==state).count();
        let initial=snapshot();
        assert_eq!(count(&initial,"occupied"),3);
        assert_eq!(count(&initial,"available_slots"),crate::pool::SLOT_COUNT-3);
        assert_eq!(state_count(&initial,"reserved"),2);
        assert_eq!(state_count(&initial,"reconcile"),1);
        let offer=s.pool_handoff(&current).unwrap();
        let worker=s.connect_pool_runtime_with_consent(&current,offer["invitation"].as_str().unwrap(),"worker").unwrap();
        let no_inbox=snapshot();
        assert_eq!(count(&no_inbox,"connected"),1);
        assert_eq!(count(&no_inbox,"available_agents"),1);
        assert_eq!(state_count(&no_inbox,"no_inbox"),1);
        let assignment=s.assign_pool_runtime(&current,&active).unwrap();
        let idle=snapshot();
        assert_eq!(count(&idle,"assigned"),1);
        assert_eq!(count(&idle,"working"),0);
        assert_eq!(state_count(&idle,"connected_idle"),1);
        let msg=s.send_user_composed_to(&active,Some(&assignment.id),"Start the isolated fixture.",&[],None).unwrap();
        s.managed_inbox(&current,&worker.runtime_token,&assignment.id).unwrap();
        s.ack_managed_message(&current,&worker.runtime_token,&assignment.id,msg).unwrap();
        let retained=snapshot();
        assert_eq!(count(&retained,"connected"),1);
        assert_eq!(count(&retained,"assigned"),1);
        assert_eq!(count(&retained,"working"),1);
        assert_eq!(count(&retained,"occupied"),3);
        assert_eq!(state_count(&retained,"reserved"),1);
        assert_eq!(state_count(&retained,"working"),1);
        assert_eq!(retained["host_state_verified"],false);
        {
            let db=s.0.lock().unwrap();
            db.execute("UPDATE pool_runs SET phase='disconnected' WHERE id=?1",[&reserved]).unwrap();
        }
        let after_disconnect=snapshot();
        assert_eq!(count(&after_disconnect,"occupied"),2);
        assert_eq!(state_count(&after_disconnect,"reserved"),0);
        assert!(!after_disconnect.to_string().contains(&reserved));
        for id in [scoped,held,active,recon,old,reserved,current,waiting,prior] {
            assert!(!retained.to_string().contains(&id));
        }
    }

    #[test]
    fn host_read_restart_revokes_previous_secret_and_persists_chat(){
        let path=Path::new("target").join(format!("host-read-fixture-{}.sqlite",uuid::Uuid::new_v4()));
        let mut cleanup=vec![path.clone()];
        for suffix in ["-wal","-shm"] {
            cleanup.push(path.with_file_name(format!("{}{suffix}",path.file_name().unwrap().to_string_lossy())));
        }
        struct Fixture(Vec<PathBuf>);
        impl Drop for Fixture{
            fn drop(&mut self){for path in &self.0{let _=std::fs::remove_file(path);}}
        }
        let _cleanup=Fixture(cleanup);
        let s=Store::open_with_desktop(&path,true).unwrap();
        let chat=s.create_pool_chat("Read restart fixture",false).unwrap();
        let old=mint(&s,Some(&chat)).unwrap();
        let secret=token(&old);
        assert!(s.host_handoff_read(secret,"history",Some(&chat),None,None).is_ok());
        assert!(!std::fs::read(&path).unwrap().windows(secret.len()).any(|bytes|bytes==secret.as_bytes()));
        drop(s);
        let reopened=Store::open_with_desktop(&path,true).unwrap();
        assert!(reopened.host_handoff_read(secret,"history",Some(&chat),None,None).is_err());
        let fresh=mint(&reopened,Some(&chat)).unwrap();
        assert!(reopened.host_handoff_read(token(&fresh),"history",Some(&chat),None,None).is_ok());
    }
}
