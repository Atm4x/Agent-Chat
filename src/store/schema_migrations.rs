//! Ordered versioned schema/data migrations under the Store startup transaction.
//! No process lifecycle actions or message rewriting belong in this module.
use super::*;

struct Step {
    version:i64,
    name:&'static str,
    run:fn(&Connection)->Result<()>,
}
const STEPS:&[Step]=&[
    Step{version:1,name:"pending-agent-address-schema",run:pending_address_schema},
    Step{version:2,name:"historical-worker-address-backfill",run:backfill},
    Step{version:3,name:"historical-queue-escrow-schema",run:escrow_schema},
    Step{version:4,name:"historical-queue-escrow-backfill",run:escrow_backfill},
    Step{version:5,name:"prune-unoccupied-historical-addresses",run:prune_unoccupied_addresses},
    Step{version:6,name:"locally-issued-worker-identities",run:local_worker_identities},
    Step{version:7,name:"passive-host-session-reference",run:host_session_reference},
];

fn host_session_reference(db:&Connection)->Result<()> {
    db.execute_batch("CREATE TABLE pool_host_session_refs(
        agent_ref TEXT PRIMARY KEY REFERENCES pool_agent_identities(agent_ref) ON DELETE CASCADE,
        host_session_ref TEXT NOT NULL
    );
    CREATE TABLE pool_slot_last_identity(
        slot INTEGER PRIMARY KEY,
        run_id TEXT NOT NULL REFERENCES pool_agent_runs(run_id) ON DELETE CASCADE
    );
    INSERT INTO pool_slot_last_identity(slot,run_id)
        SELECT slot,id FROM(
            SELECT r.slot,r.id,row_number() OVER(PARTITION BY r.slot ORDER BY r.connected_at DESC,r.rowid DESC) AS position
            FROM pool_runs r JOIN pool_agent_runs ar ON ar.run_id=r.id WHERE r.connected_at IS NOT NULL
        ) WHERE position=1;").map_err(err)
}

pub(super) fn apply(db:&Connection)->Result<()> {
    apply_steps(db,STEPS)
}

fn apply_steps(db:&Connection,steps:&[Step])->Result<()> {
    // Caller owns the private startup transaction; schema, data and each
    // ledger receipt roll back together on any failure.
    db.execute_batch("CREATE TABLE IF NOT EXISTS schema_migrations(
        version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at INTEGER NOT NULL
    )").map_err(err)?;
    let records={
        let mut stmt=db.prepare("SELECT version,name FROM schema_migrations ORDER BY version").map_err(err)?;
        let rows=stmt.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        rows
    };
    if records.len()>steps.len() || records.iter().zip(steps).any(|((version,name),step)|*version!=step.version || name!=step.name){
        return Err("Unsupported or inconsistent database migration ledger".into());
    }
    for step in &steps[records.len()..]{
        (step.run)(db)?;
        db.execute("INSERT INTO schema_migrations(version,name,applied_at) VALUES(?1,?2,unixepoch())",
            params![step.version,step.name]).map_err(err)?;
    }
    Ok(())
}

fn pending_address_schema(db:&Connection)->Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS pool_agent_pending_addresses(
        agent_ref TEXT PRIMARY KEY, previous_run_id TEXT NOT NULL UNIQUE REFERENCES pool_runs(id),
        queue_run_id TEXT UNIQUE REFERENCES pool_runs(id)
    )").map_err(err)
}

fn escrow_schema(db:&Connection)->Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS pool_historical_escrows(
        run_id TEXT PRIMARY KEY REFERENCES pool_runs(id), assignment_id TEXT NOT NULL UNIQUE REFERENCES pool_assignments(id),
        consumed_at INTEGER
    )").map_err(err)
}

fn escrow_backfill(db:&Connection)->Result<()> {
    // Preserve the exact old assignment only for a provably undelivered
    // desktop message and no unaccepted foreign/sender route in that inbox.
    // Already ended assignments are never reactivated.
    db.execute_batch("INSERT INTO pool_historical_escrows(run_id,assignment_id)
        SELECT p.previous_run_id,a.id FROM pool_agent_pending_addresses p
        JOIN pool_runs r ON r.id=p.previous_run_id
        JOIN pool_assignments a ON a.run_id=r.id AND a.ended_at IS NULL
        JOIN pool_chats c ON c.id=a.chat_id AND c.archived=0
        WHERE p.queue_run_id IS NULL AND r.phase IN ('connected','reconcile')
          AND EXISTS(SELECT 1 FROM messages m JOIN pool_message_origin o ON o.message_id=m.id
              WHERE m.agent=a.chat_id AND m.role='user' AND m.id>a.after_id
                AND o.run_id=r.id AND o.assignment_id=a.id AND o.source='desktop'
                AND NOT EXISTS(SELECT 1 FROM agent_receipts rec WHERE rec.message_id=m.id))
          AND NOT EXISTS(SELECT 1 FROM messages m
              WHERE m.agent=a.chat_id AND m.role='user' AND m.id>a.after_id
              AND NOT EXISTS(SELECT 1 FROM agent_receipts rec WHERE rec.message_id=m.id AND rec.acknowledged=1)
              AND NOT EXISTS(SELECT 1 FROM pool_message_origin o WHERE o.message_id=m.id
                  AND o.run_id=r.id AND o.assignment_id=a.id AND o.source='desktop'));
        UPDATE pool_agent_pending_addresses SET queue_run_id=previous_run_id
          WHERE queue_run_id IS NULL AND EXISTS(SELECT 1 FROM pool_historical_escrows e
              WHERE e.run_id=previous_run_id AND e.consumed_at IS NULL);").map_err(err)?;
    let chats={
        let mut stmt=db.prepare("SELECT a.chat_id FROM pool_historical_escrows e JOIN pool_assignments a ON a.id=e.assignment_id").map_err(err)?;
        let rows=stmt.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        rows
    };
    for chat in chats {Store::revoke_managed_assignment_execution(db,&chat)?;}
    Ok(())
}

fn stable_address(device:&str,run:&str)->String{
    // UUIDv8 uses a specified domain-separated SHA256 mapping. No host routing
    // identifier is exposed. Device ID keeps the address installation-scoped.
    let digest=approval::hash(format!("agent-chat/offline-address/v1\0{device}\0{run}").as_bytes());
    let mut bytes=[0u8;16];bytes.copy_from_slice(&digest[..16]);
    bytes[6]=(bytes[6]&0x0f)|0x80;
    bytes[8]=(bytes[8]&0x3f)|0x80;
    Uuid::from_bytes(bytes).to_string()
}

fn local_worker_identities(db:&Connection)->Result<()> {
    // Drop/recreate only the two referencing tables, retaining their exact
    // rows. NULL denotes a local Worker, never an invented Dot grant.
    db.execute_batch("
        CREATE TEMP TABLE migration_v6_runs AS SELECT * FROM pool_agent_runs;
        CREATE TEMP TABLE migration_v6_restores AS SELECT * FROM pool_agent_restore_requests;
        DROP TABLE pool_agent_runs;
        DROP TABLE pool_agent_restore_requests;
        ALTER TABLE pool_agent_identities RENAME TO migration_v6_identities;
        CREATE TABLE pool_agent_identities(
            agent_ref TEXT PRIMARY KEY, credential_hash TEXT NOT NULL,
            role TEXT NOT NULL CHECK(role IN ('worker','leader')), model TEXT NOT NULL,
            grant_id TEXT REFERENCES pool_dot_access_grants(id),
            CHECK(role='worker' OR grant_id IS NOT NULL));
        INSERT INTO pool_agent_identities SELECT * FROM migration_v6_identities;
        CREATE TABLE pool_agent_runs(
            run_id TEXT PRIMARY KEY REFERENCES pool_runs(id),
            agent_ref TEXT NOT NULL REFERENCES pool_agent_identities(agent_ref));
        CREATE INDEX pool_agent_run_by_identity ON pool_agent_runs(agent_ref);
        INSERT INTO pool_agent_runs SELECT * FROM migration_v6_runs;
        CREATE TABLE pool_agent_restore_requests(
            request_id TEXT PRIMARY KEY, agent_ref TEXT NOT NULL REFERENCES pool_agent_identities(agent_ref));
        INSERT INTO pool_agent_restore_requests SELECT * FROM migration_v6_restores;
        DROP TABLE migration_v6_identities;
        DROP TABLE migration_v6_runs;
        DROP TABLE migration_v6_restores;
    ").map_err(err)
}

fn prune_unoccupied_addresses(db:&Connection)->Result<()> {
    // The slot snapshot includes only the active pool phases (including
    // reconcile). A past execution is not a recipient just because it had a
    // slot number. Preserve exact pending queues, even when their old slot is
    // vacant or has another occupant; they are not shown in the picker.
    let active=pool_store::ACTIVE;
    db.execute_batch(&format!("
        DELETE FROM chat_recipient_selection
         WHERE NOT EXISTS(
            SELECT 1 FROM pool_runs r
            WHERE r.role='worker' AND r.phase IN ({active}) AND (
                EXISTS(SELECT 1 FROM pool_agent_runs ar
                    WHERE ar.run_id=r.id AND ar.agent_ref=chat_recipient_selection.agent_ref)
                OR EXISTS(SELECT 1 FROM pool_agent_pending_addresses p
                    WHERE p.previous_run_id=r.id AND p.agent_ref=chat_recipient_selection.agent_ref)
            ));
        DELETE FROM pool_agent_pending_addresses AS p
         WHERE NOT EXISTS(SELECT 1 FROM pool_runs r
                   WHERE r.id=p.previous_run_id AND r.phase IN ({active}))
           AND NOT EXISTS(SELECT 1 FROM pool_assignments a
                   WHERE a.run_id IN (p.queue_run_id,p.previous_run_id) AND a.ended_at IS NULL)
           AND NOT EXISTS(SELECT 1 FROM pool_message_origin o
                   JOIN messages m ON m.id=o.message_id AND m.role='user'
                   WHERE o.run_id IN (p.queue_run_id,p.previous_run_id)
                   AND NOT EXISTS(SELECT 1 FROM agent_receipts rec
                           WHERE rec.message_id=m.id AND rec.acknowledged=1));"
    )).map_err(err)
}

fn backfill(db:&Connection)->Result<()> {
    let device:String=db.query_row("SELECT device FROM owner_config WHERE singleton=1",[],|r|r.get(0)).map_err(err)?;
    let mut stmt=db.prepare("SELECT r.id FROM pool_runs r
        WHERE r.role='worker'
          AND NOT EXISTS(SELECT 1 FROM pool_agent_runs ar WHERE ar.run_id=r.id)
          AND NOT EXISTS(SELECT 1 FROM pool_agent_pending_addresses p WHERE p.previous_run_id=r.id OR p.queue_run_id=r.id)
          AND (r.phase IN ('connected','reconcile') OR (r.phase='disconnected' AND r.connected_at IS NOT NULL AND NOT EXISTS(
              SELECT 1 FROM pool_runs newer WHERE newer.slot=r.slot
                AND (newer.phase IN ('pending','accepted','connected','reconcile')
                     OR (newer.connected_at IS NOT NULL AND newer.rowid>r.rowid))
          ))) ORDER BY r.slot,r.rowid").map_err(err)?;
    let rows=stmt.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
    for run in rows{
        let id=stable_address(&device,&run);
        if db.query_row("SELECT EXISTS(SELECT 1 FROM pool_agent_identities WHERE agent_ref=?1)",[&id],|r|r.get::<_,bool>(0)).map_err(err)?{
            return Err("Offline-address identity collision; no migration was applied".into());
        }
        db.execute("INSERT INTO pool_agent_pending_addresses(agent_ref,previous_run_id) VALUES(?1,?2)",params![id,run]).map_err(err)?;
    }
    Ok(())
}

#[cfg(test)]
fn synthetic_fixture(db:&Connection)->Result<()> {
    let path=db.path().unwrap_or("");
    if path.is_empty() || path==":memory:"{return Ok(());}
    let target=std::env::current_dir().map_err(|e|e.to_string())?.join("target").canonicalize().map_err(|e|e.to_string())?;
    let actual=std::path::Path::new(path).canonicalize().map_err(|e|e.to_string())?;
    if !actual.starts_with(target){return Err("Offline migration fixture requires an isolated target database".into());}
    Ok(())
}
#[cfg(test)]
impl Store {
    pub(crate) fn fixture_rewind_offline_migration(&self)->Result<()> {
        let mut db=self.0.lock().unwrap();
        synthetic_fixture(&db)?;
        let tx=db.transaction().map_err(err)?;
        tx.execute_batch("DROP TABLE pool_slot_last_identity; DROP TABLE pool_host_session_refs; DROP TABLE pool_historical_escrows; DROP TABLE pool_agent_pending_addresses; DROP TABLE schema_migrations;").map_err(err)?;
        tx.commit().map_err(err)
    }
    pub(crate) fn fixture_apply_offline_migration(&self)->Result<()> {
        let mut db=self.0.lock().unwrap();
        synthetic_fixture(&db)?;
        let tx=db.transaction().map_err(err)?;
        apply(&tx)?;
        tx.commit().map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn v5_prunes_detached_addresses_and_selections_but_retains_exact_orphan_mail_on_reopen(){
        let path=std::env::current_dir().unwrap().join("target").join(format!("slot-picker-v5-{}.sqlite3",Uuid::new_v4()));
        let store=Store::open_with_desktop(&path,true).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Synthetic old slot queue",true).unwrap();
        let other_chat=store.create_pool_chat("Synthetic stale selection",false).unwrap();
        let current_chat=store.create_pool_chat("Synthetic current selection",false).unwrap();
        let launch=|slot| {
            let run=store.queue_pool_launch(&Uuid::new_v4().to_string(),None,Some(slot),"gpt-6.2-sol","worker",20).unwrap();
            let ticket=store.pool_handoff(&run).unwrap();
            store.connect_pool_runtime_with_consent(&run,ticket["invitation"].as_str().unwrap(),"worker").unwrap();
            run
        };
        let retire=|run:&str| {
            store.0.lock().unwrap().execute("UPDATE pool_runs SET phase='disconnected',runtime_hash=NULL WHERE id=?1",[run]).unwrap();
        };
        let removed=launch(2);
        retire(&removed);
        let orphan=launch(3);
        retire(&orphan);
        let earlier=launch(1);
        retire(&earlier);
        let current=launch(1);
        store.fixture_rewind_offline_migration().unwrap();
        {
            let mut db=store.0.lock().unwrap();
            let tx=db.transaction().unwrap();
            apply_steps(&tx,&STEPS[..4]).unwrap();
            tx.commit().unwrap();
        }
        let removed_ref=store.pending_historical_agent_ref(&removed).unwrap().unwrap();
        let orphan_ref=store.pending_historical_agent_ref(&orphan).unwrap().unwrap();
        let current_ref=store.pending_historical_agent_ref(&current).unwrap().unwrap();
        {
            // Construct a v4 fixture without calling the modern picker, which
            // joins v7 metadata that this synthetic database does not have yet.
            let db=store.0.lock().unwrap();
            for (chat,agent) in [(&chat,&orphan_ref),(&other_chat,&removed_ref),(&current_chat,&current_ref)] {
                db.execute("INSERT INTO chat_recipient_selection(chat_id,agent_ref) VALUES(?1,?2)",
                    params![chat,agent]).unwrap();
            }
        }
        let mid=store.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::Identity(&orphan_ref)),
            "Synthetic detached queue", &[],None).unwrap();
        let provenance=|s:&Store|s.0.lock().unwrap().query_row(
            "SELECT run_id,assignment_id,source FROM pool_message_origin WHERE message_id=?1",[mid],
            |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).unwrap();
        let original=provenance(&store);
        let (unrelated,unrelated_key)=store.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
        {
            let mut db=store.0.lock().unwrap();
            db.execute_batch("CREATE TRIGGER synthetic_v5_abort BEFORE DELETE ON pool_agent_pending_addresses
                              BEGIN SELECT raise(ABORT,'synthetic v5 failure'); END;").unwrap();
            {
                let tx=db.transaction().unwrap();
                assert!(apply(&tx).unwrap_err().contains("synthetic v5 failure"));
            }
            assert_eq!(db.query_row("SELECT count(*) FROM chat_recipient_selection",[],|r|r.get::<_,i64>(0)).unwrap(),3);
            assert_eq!(db.query_row("SELECT max(version) FROM schema_migrations",[],|r|r.get::<_,i64>(0)).unwrap(),4);
            db.execute_batch("DROP TRIGGER synthetic_v5_abort").unwrap();
        }
        drop(store);
        for _ in 0..2 {
            let store=Store::open_with_desktop(&path,true).unwrap();
            assert!(store.pending_historical_agent_ref(&removed).unwrap().is_none());
            assert!(store.pending_historical_agent_ref(&earlier).unwrap().is_none());
            assert_eq!(store.pending_historical_agent_ref(&current).unwrap().as_deref(),Some(current_ref.as_str()));
            assert_eq!(store.pending_historical_agent_ref(&orphan).unwrap().as_deref(),Some(orphan_ref.as_str()));
            assert_eq!(store.chat_recipient_selections().unwrap(),[(current_chat.clone(),current_ref.clone())].into_iter().collect());
            let snapshot=store.pool_snapshot().unwrap();
            assert_eq!(snapshot.slots.len(),1);
            assert_eq!(snapshot.slots[0].run_id,current);
            assert_eq!(provenance(&store),original);
            assert_eq!(store.history(&chat).unwrap().iter().map(|m|(m.id,m.delivered)).collect::<Vec<_>>(),vec![(mid,false)]);
            assert_eq!(store.0.lock().unwrap().query_row("SELECT version FROM schema_migrations ORDER BY version DESC LIMIT 1",[],|r|r.get::<_,i64>(0)).unwrap(),7);
        }
        let store=Store::open_with_desktop(&path,true).unwrap();
        assert!(store.connect_agent_identity(&unrelated,&unrelated_key,None).unwrap().assignment.is_none());
        let key=approval::nonce().unwrap();
        {
            let mut db=store.0.lock().unwrap();
            let tx=db.transaction().unwrap();
            let grant=tx.query_row("SELECT grant_id FROM pool_agent_identities WHERE agent_ref=?1",[&unrelated],|r|r.get::<_,String>(0)).unwrap();
            Store::adopt_pending_agent_in(&tx,&grant,&orphan_ref,&orphan,"completed",&hashed(&key)).unwrap();
            tx.commit().unwrap();
        }
        let exact=store.connect_agent_identity(&orphan_ref,&key,None).unwrap();
        assert_eq!(exact.run_id,original.0);
        let assignment=exact.assignment.unwrap();
        assert_eq!(assignment.id,original.1);
        assert_eq!(store.managed_inbox(&exact.run_id,&exact.runtime_token,&assignment.id).unwrap()[0].id,mid);
    }

    #[test]
    fn migration_conflict_rolls_back_schema_and_data_and_rejects_inconsistent_ledger(){
        let store=Store::open_with_desktop(std::path::Path::new(":memory:"),true).unwrap();
        let run=store.queue_pool_launch(&Uuid::new_v4().to_string(),None,Some(1),"gpt-6.2-sol","worker",20).unwrap();
        let ticket=store.pool_handoff(&run).unwrap();
        store.connect_pool_runtime_with_consent(&run,ticket["invitation"].as_str().unwrap(),"worker").unwrap();
        let (id,_)=store.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
        store.fixture_rewind_offline_migration().unwrap();
        {
            let mut db=store.0.lock().unwrap();
            let device=db.query_row("SELECT device FROM owner_config WHERE singleton=1",[],|r|r.get::<_,String>(0)).unwrap();
            let collision=stable_address(&device,&run);
            db.execute("UPDATE pool_agent_identities SET agent_ref=?2 WHERE agent_ref=?1",params![id,collision]).unwrap();
            {
                let tx=db.transaction().unwrap();
                assert!(apply(&tx).unwrap_err().contains("collision"));
                // Drop without commit: DDL and recorded v1 must roll back together.
            }
            assert_eq!(db.query_row("SELECT count(*) FROM sqlite_schema WHERE name='pool_agent_pending_addresses'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
            assert_eq!(db.query_row("SELECT count(*) FROM sqlite_schema WHERE name='schema_migrations'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
            assert_eq!(db.query_row("SELECT count(*) FROM pool_runs WHERE id=?1",[&run],|r|r.get::<_,i64>(0)).unwrap(),1);
            assert_eq!(db.query_row("SELECT count(*) FROM pool_agent_identities WHERE agent_ref=?1",[collision],|r|r.get::<_,i64>(0)).unwrap(),1);
            db.execute_batch("CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY,name TEXT NOT NULL,applied_at INTEGER NOT NULL)").unwrap();
            for (version,name) in [(7,"future unknown"),(1,"wrong name"),(2,"historical-worker-address-backfill")]{
                db.execute("INSERT INTO schema_migrations VALUES(?1,?2,unixepoch())",params![version,name]).unwrap();
                {
                    let tx=db.transaction().unwrap();
                    assert!(apply(&tx).unwrap_err().contains("migration ledger"));
                }
                assert_eq!(db.query_row("SELECT count(*) FROM schema_migrations",[],|r|r.get::<_,i64>(0)).unwrap(),1);
                db.execute("DELETE FROM schema_migrations WHERE version=?1",[version]).unwrap();
            }
        }
    }

    #[test]
    fn old_format_backfill_is_versioned_stable_and_preserves_prior_message_provenance(){
        let path=std::env::current_dir().unwrap().join("target").join(format!("offline-migration-{}.sqlite3",Uuid::new_v4()));
        let store=Store::open_with_desktop(&path,true).unwrap();
        store.authorize_synthetic_owner_for_acceptance();
        let chat=store.create_pool_chat("Synthetic historical conversation",true).unwrap();
        let run=store.queue_pool_launch(&Uuid::new_v4().to_string(),None,Some(1),"gpt-6.2-sol","worker",20).unwrap();
        let ticket=store.pool_handoff(&run).unwrap();
        let old=store.connect_pool_runtime_with_consent(&run,ticket["invitation"].as_str().unwrap(),"worker").unwrap();
        let mid=store.send_user_to_recipient(&chat,Some(crate::store::OutboundRecipient::AvailableWorker(&run)),"Synthetic old pending text",&[],None).unwrap();
        let origin={
            let db=store.0.lock().unwrap();
            db.query_row("SELECT run_id,assignment_id,source FROM pool_message_origin WHERE message_id=?1",[mid],
                |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).unwrap()
        };
        store.fixture_rewind_offline_migration().unwrap();
        drop(store);
        let store=Store::open_with_desktop(&path,true).unwrap();
        let id=store.pending_historical_agent_ref(&run).unwrap().unwrap();
        assert_eq!(Uuid::parse_str(&id).unwrap().get_version_num(),8);
        assert!(store.pool_runtime_state(&run,&old.runtime_token).is_err());
        let history=store.history(&chat).unwrap();
        let row=history.iter().find(|r|r.id==mid).unwrap();
        assert_eq!(row.text,"Synthetic old pending text");
        assert!(!row.delivered);
        {
            let db=store.0.lock().unwrap();
            let saved=db.query_row("SELECT run_id,assignment_id,source FROM pool_message_origin WHERE message_id=?1",[mid],
                |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).unwrap();
            assert_eq!(saved,origin);
            assert_eq!(db.query_row("SELECT count(*) FROM steering_audit WHERE message_id=?1 AND event='owner_message.signed'",[mid],|r|r.get::<_,i64>(0)).unwrap(),1);
            let records=db.query_row("SELECT count(*) FROM schema_migrations",[],|r|r.get::<_,i64>(0)).unwrap();
            assert_eq!(records,6);
            let expected=stable_address(&db.query_row("SELECT device FROM owner_config WHERE singleton=1",[],|r|r.get::<_,String>(0)).unwrap(),&run);
            assert_eq!(id,expected);
        }
        store.fixture_apply_offline_migration().unwrap();
        assert_eq!(store.pending_historical_agent_ref(&run).unwrap().as_deref(),Some(id.as_str()));
        drop(store);
        let store=Store::open_with_desktop(&path,true).unwrap();
        assert_eq!(store.pending_historical_agent_ref(&run).unwrap().as_deref(),Some(id.as_str()));
        let row=store.history(&chat).unwrap().into_iter().find(|r|r.id==mid).unwrap();
        assert_eq!(row.text,"Synthetic old pending text");
        assert!(!row.delivered);
        let (other,other_key)=store.fixture_enroll_identity("gpt-6.2-sol","worker").unwrap();
        assert!(store.connect_agent_identity(&other,&other_key,None).unwrap().assignment.is_none());
        let key=approval::nonce().unwrap();
        {
            let mut db=store.0.lock().unwrap();
            let tx=db.transaction().unwrap();
            let grant=tx.query_row("SELECT grant_id FROM pool_agent_identities WHERE agent_ref=?1",[&other],|r|r.get::<_,String>(0)).unwrap();
            Store::adopt_pending_agent_in(&tx,&grant,&id,&run,"completed",&hashed(&key)).unwrap();
            tx.commit().unwrap();
        }
        // Adoption itself does not deliver. An intervening restart preserves
        // the canonical escrow until the matching identity connects.
        drop(store);
        let store=Store::open_with_desktop(&path,true).unwrap();
        assert!(store.connect_agent_identity(&id,&other_key,None).is_err());
        let actual=store.connect_agent_identity(&id,&key,None).unwrap();
        assert_eq!(actual.run_id,origin.0);
        let assignment=actual.assignment.unwrap();
        assert_eq!(assignment.id,origin.1);
        assert!(store.pool_runtime_state(&run,&old.runtime_token).is_err());
        let rows=store.managed_inbox(&actual.run_id,&actual.runtime_token,&assignment.id).unwrap();
        assert_eq!(rows.len(),1);assert_eq!(rows[0].id,mid);
        assert_eq!(rows[0].signature_present,Some(true));
        assert!(!rows[0].owner_receipt_available);
        let rev=rows[0].revision.unwrap_or(0);
        store.report_signature_check(&actual.run_id,&actual.runtime_token,&assignment.id,mid,rev,"checking").unwrap();
        assert!(store.report_signature_check(&actual.run_id,&actual.runtime_token,&assignment.id,mid,rev,"unsigned").is_err());
        store.report_signature_check(&actual.run_id,&actual.runtime_token,&assignment.id,mid,rev,"unavailable").unwrap();
        assert!(!store.history(&chat).unwrap().iter().find(|r|r.id==mid).unwrap().read);
        assert!(store.history(&chat).unwrap().iter().find(|r|r.id==mid).unwrap().delivered);
        let db=store.0.lock().unwrap();
        let same=db.query_row("SELECT run_id,assignment_id,source FROM pool_message_origin WHERE message_id=?1",[mid],
            |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).unwrap();
        assert_eq!(same,origin);
        assert_eq!(db.query_row("SELECT consumed_at IS NOT NULL FROM pool_historical_escrows WHERE run_id=?1",[&run],|r|r.get::<_,bool>(0)).unwrap(),true);
        drop(db);
        drop(store);
        let _=std::fs::remove_file(path);
    }
}
