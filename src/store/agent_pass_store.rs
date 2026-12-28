//! Public progress grouping; never an authorization, inference, or scheduling signal.
use super::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AgentPass {
    pub id:i64,
    pub model:String,
    pub role:String,
    pub first_owner_message_id:i64,
    pub through_owner_message_id:i64,
    pub first_row_id:Option<i64>,
    pub last_row_id:Option<i64>,
    pub final_message_id:Option<i64>,
    pub steering_count:u32,
    pub member_count:u32,
    pub tool_count:u32,
    pub last_steering_id:Option<i64>,
    pub started_ms:i64,
    pub ended_ms:Option<i64>,
    pub outcome:&'static str,
}

pub(super) const HISTORICAL_STEERING:&str="m.agent=p.chat AND m.role='user'
            AND m.id>p.first_owner_message_id AND m.id<=p.through_owner_message_id
            AND o.assignment_id=p.assignment AND o.run_id=p.run AND o.source='desktop'
            AND e.kind='message'
            AND EXISTS(SELECT 1 FROM steering_audit sa WHERE sa.agent=m.agent AND sa.message_id=m.id
                AND sa.revision=e.revision AND sa.event='inbox.acknowledged'
                AND (p.ended_ms IS NULL OR sa.created_at_ms<=p.ended_ms))";

fn stamp()->i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default().as_millis().min(i64::MAX as u128) as i64
}

impl Store {
    pub(crate) fn agent_pass_generation(&self)->u64 {
        self.3.agent_pass_generation.load(std::sync::atomic::Ordering::Acquire)
    }

    pub(super) fn bump_agent_pass_generation(&self){
        self.3.agent_pass_generation.fetch_add(1,std::sync::atomic::Ordering::AcqRel);
    }

    #[cfg(test)]
    pub(crate) fn fixture_closed_pass_elapsed(&self,id:i64,millis:i64)->Result<()> {
        let db=self.0.lock().unwrap();
        if db.path()!=Some(""){return Err("Only an in-memory history fixture may adjust elapsed display".into());}
        if db.execute("UPDATE agent_passes SET started_ms=ended_ms-?2 WHERE id=?1 AND ended_ms IS NOT NULL",params![id,millis]).map_err(err)?!=1{return Err("No closed fixture pass".into());}
        Ok(())
    }

    pub(super) fn init_agent_passes(db:&Connection)->Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS agent_passes(
            id INTEGER PRIMARY KEY,
            chat TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
            assignment TEXT NOT NULL,
            run TEXT NOT NULL,
            first_owner_message_id INTEGER NOT NULL,
            through_owner_message_id INTEGER NOT NULL,
            first_row_id INTEGER,
            last_row_id INTEGER,
            final_message_id INTEGER,
            started_ms INTEGER NOT NULL,
            observed_ms INTEGER NOT NULL,
            ended_ms INTEGER,
            outcome TEXT NOT NULL CHECK(outcome IN ('active','completed','disconnected')),
            UNIQUE(assignment, first_owner_message_id)
        );
        CREATE UNIQUE INDEX IF NOT EXISTS agent_passes_open ON agent_passes(assignment) WHERE ended_ms IS NULL;
        CREATE INDEX IF NOT EXISTS agent_passes_owner ON agent_passes(chat,first_owner_message_id);
        CREATE TABLE IF NOT EXISTS agent_pass_members(
            message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
            pass_id INTEGER NOT NULL REFERENCES agent_passes(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS agent_pass_members_by_pass ON agent_pass_members(pass_id,message_id);
        UPDATE agent_passes SET ended_ms=max(started_ms,observed_ms),
            outcome='disconnected' WHERE ended_ms IS NULL
            AND EXISTS(SELECT 1 FROM pool_assignments a WHERE a.id=agent_passes.assignment AND a.ended_at IS NOT NULL);").map_err(err)
    }

    /// The caller has validated this exact inbox receipt and assignment.
    pub(super) fn claim_agent_pass(db:&Connection,a:&crate::pool::Assignment,run:&str,mid:i64)->Result<()> {
        if db.execute("UPDATE agent_passes SET through_owner_message_id=max(through_owner_message_id,?3),
              observed_ms=CASE WHEN ?3>through_owner_message_id THEN max(observed_ms,?4) ELSE observed_ms END
            WHERE assignment=?1 AND run=?2 AND ended_ms IS NULL",params![a.id,run,mid,stamp()]).map_err(err)?!=0 {
            return Ok(());
        }
        // A redelivered ACK can never resurrect a closed pass or reset its clock.
        db.execute("INSERT INTO agent_passes(chat,assignment,run,first_owner_message_id,through_owner_message_id,started_ms,observed_ms,outcome)
            SELECT ?1,?2,?3,?4,?4,?5,?5,'active'
            WHERE NOT EXISTS(SELECT 1 FROM agent_passes WHERE assignment=?2 AND through_owner_message_id>=?4)",
            params![a.chat_id,a.id,run,mid,stamp()]).map_err(err)?;
        Ok(())
    }

    pub(super) fn append_agent_pass_row(db:&Connection,a:&crate::pool::Assignment,run:&str,mid:i64)->Result<()> {
        let current=||db.query_row("SELECT id FROM agent_passes WHERE assignment=?1 AND run=?2 AND ended_ms IS NULL",
            params![a.id,run],|r|r.get::<_,i64>(0)).optional().map_err(err);
        let mut id=current()?;
        // Read-only tools may be allowed after delivery but before an ACK.
        // A public output is evidence of activity only when an exact owner
        // message was actually delivered on that assignment.
        if id.is_none(){
            let delivered=db.query_row("SELECT max(o.message_id) FROM pool_effective_owner_routes o
                JOIN agent_receipts r ON r.message_id=o.message_id WHERE o.assignment_id=?1
                AND o.run_id=?2 AND o.source='desktop'
                AND (NOT EXISTS(SELECT 1 FROM pool_reservation_owner_tasks t WHERE t.message_id=o.message_id) OR EXISTS(SELECT 1 FROM managed_signature_checks sc JOIN inbox_entries e ON e.message_id=sc.message_id AND e.revision=sc.revision WHERE sc.message_id=o.message_id AND sc.run_id=o.run_id AND sc.assignment_id=o.assignment_id))",
                params![a.id,run],|r|r.get::<_,Option<i64>>(0)).map_err(err)?;
            if let Some(owner)=delivered{
                Self::claim_agent_pass(db,a,run,owner)?;
                id=current()?;
            }
        }
        let Some(id)=id else{return Ok(())};
        db.execute("INSERT INTO agent_pass_members(message_id,pass_id) VALUES(?1,?2)",params![mid,id]).map_err(err)?;
        db.execute("UPDATE agent_passes SET first_row_id=coalesce(first_row_id,?2),last_row_id=?2,observed_ms=max(observed_ms,?3) WHERE id=?1",params![id,mid,stamp()]).map_err(err)?;
        Ok(())
    }

    pub(super) fn finish_agent_pass(db:&Connection,a:&crate::pool::Assignment,run:&str,through:Option<i64>,final_id:Option<i64>)->Result<()>{
        let record=db.query_row("SELECT id,first_owner_message_id,through_owner_message_id FROM agent_passes
            WHERE assignment=?1 AND run=?2 AND ended_ms IS NULL",params![a.id,run],
            |r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?))).optional().map_err(err)?;
        let Some((id,first,claimed))=record else{return Ok(())};
        let through=through.unwrap_or(claimed);
        if through<first{return Ok(());}
        if let Some(mid)=final_id {Self::append_agent_pass_row(db,a,run,mid)?;}
        db.execute("UPDATE agent_passes SET through_owner_message_id=?2, final_message_id=?3,
            ended_ms=max(started_ms,?4),outcome='completed' WHERE id=?1",params![id,through,final_id,stamp()]).map_err(err)?;
        // An explicitly settled older prefix can leave newer, already-ACKed work.
        // Begin a fresh pass for the next exact acknowledged owner message.
        if claimed>through {
            let next=db.query_row("SELECT min(o.message_id) FROM pool_effective_owner_routes o
                JOIN agent_receipts r ON r.message_id=o.message_id
                WHERE o.assignment_id=?1 AND o.run_id=?2 AND o.source='desktop'
                AND r.acknowledged=1 AND o.message_id>?3 AND o.message_id<=?4",
                params![a.id,run,through,claimed],|r|r.get::<_,Option<i64>>(0)).map_err(err)?;
            if let Some(next)=next{
                Self::claim_agent_pass(db,a,run,next)?;
                if claimed>next{Self::claim_agent_pass(db,a,run,claimed)?;}
            }
        }
        Ok(())
    }

    pub(super) fn disconnect_agent_pass(db:&Connection,assignment:&str)->Result<()>{
        db.execute("UPDATE agent_passes SET outcome='disconnected',ended_ms=max(started_ms,?2)
            WHERE assignment=?1 AND ended_ms IS NULL",params![assignment,stamp()]).map_err(err)?;
        Ok(())
    }

    pub(super) fn disconnect_all_agent_passes(db:&Connection)->Result<()>{
        db.execute("UPDATE agent_passes SET outcome='disconnected',ended_ms=max(started_ms,?1)
            WHERE ended_ms IS NULL",[stamp()]).map_err(err)?;
        Ok(())
    }

    #[cfg(any(feature="desktop",test))]
    pub(crate) fn agent_passes_for_rows(&self,chat:&str,ids:&[i64])->Result<HashMap<i64,AgentPass>>{
        self.agent_passes_for_rows_impl(chat,ids,0)
    }

    #[cfg(any(feature="desktop",test))]
    pub(crate) fn agent_passes_without_members(&self,chat:&str,ids:&[i64])->Result<HashMap<i64,AgentPass>>{
        self.agent_passes_for_rows_impl(chat,ids,1)
    }

    #[cfg(any(feature="desktop",test))]
    pub(crate) fn agent_passes_by_owner(&self,chat:&str,ids:&[i64])->Result<HashMap<i64,AgentPass>>{
        self.agent_passes_for_rows_impl(chat,ids,2)
    }

    #[cfg(any(feature="desktop",test))]
    fn agent_passes_for_rows_impl(&self,chat:&str,ids:&[i64],mode:u8)->Result<HashMap<i64,AgentPass>>{
        if ids.is_empty(){return Ok(HashMap::new());}
        let db=self.0.lock().unwrap();
        // A steering row is an exact accepted desktop message on the same
        // assignment/run inside the pass's settled owner prefix. Neither
        // adjacency nor the mere fact of delivery is a membership signal.
        // The immutable ACK event proves historical acceptance even after a
        // replacement transport invalidates the mutable authorization receipt.
        // Count over durable history, not the current viewport projection.
        let steering=HISTORICAL_STEERING;
        let source=if mode==2{
            "SELECT j.value AS mid,p.id AS pid FROM json_each(?2) j JOIN agent_passes p ON p.first_owner_message_id=j.value WHERE p.chat=?1".to_owned()
        }else if mode==1{
            "SELECT j.value AS mid,p.id AS pid FROM json_each(?2) j
                JOIN agent_passes p ON p.first_owner_message_id=j.value
                WHERE p.chat=?1 AND p.ended_ms IS NOT NULL AND p.first_row_id IS NULL".to_owned()
        }else{
            format!("SELECT j.value AS mid,p.id AS pid FROM json_each(?2) j
                JOIN agent_pass_members b ON b.message_id=j.value JOIN agent_passes p ON p.id=b.pass_id
                WHERE p.chat=?1
                UNION ALL SELECT j.value,p.id FROM json_each(?2) j
                JOIN messages m ON m.id=j.value JOIN pool_historical_owner_routes o ON o.message_id=m.id
                JOIN inbox_entries e ON e.message_id=m.id
                JOIN agent_passes p ON p.assignment=o.assignment_id WHERE p.chat=?1 AND {steering}")
        };
        let empty_condition=if mode==1{"AND coalesce(st.cnt,0)=0"}else{""};
        let mut query=db.prepare(&format!("WITH matches AS MATERIALIZED ({source}),
            wanted AS (SELECT DISTINCT pid FROM matches),
            stats AS MATERIALIZED (SELECT p.id AS pid,count(*) AS cnt,max(m.id) AS last
                FROM wanted w JOIN agent_passes p ON p.id=w.pid
                JOIN messages m ON m.agent=p.chat AND m.role='user' AND m.id>p.first_owner_message_id AND m.id<=p.through_owner_message_id
                JOIN pool_historical_owner_routes o ON o.message_id=m.id
                JOIN inbox_entries e ON e.message_id=m.id
                WHERE {steering} GROUP BY p.id),
            member_stats AS MATERIALIZED (SELECT b.pass_id AS pid,count(*) AS n,sum(m.role='tool') AS tools FROM wanted w JOIN agent_pass_members b ON b.pass_id=w.pid JOIN messages m ON m.id=b.message_id GROUP BY b.pass_id)
            SELECT x.mid,p.id,p.first_owner_message_id,p.through_owner_message_id,
            p.first_row_id,p.last_row_id,p.final_message_id,p.started_ms,p.ended_ms,p.outcome,r.model,r.role,coalesce(st.cnt,0),st.last,coalesce(ms.n,0),coalesce(ms.tools,0)
            FROM matches x JOIN agent_passes p ON p.id=x.pid JOIN pool_runs r ON r.id=p.run
            LEFT JOIN stats st ON st.pid=p.id LEFT JOIN member_stats ms ON ms.pid=p.id WHERE p.chat=?1 {empty_condition}")).map_err(err)?;
        let encoded=serde_json::to_string(ids).map_err(|e|e.to_string())?;
        let rows=query.query_map(params![chat,encoded],|r|{
            let outcome=match r.get::<_,String>(9)?.as_str(){
                "active"=>"active","completed"=>"completed",_=>"disconnected",
            };
            Ok((r.get(0)?,AgentPass{id:r.get(1)?,first_owner_message_id:r.get(2)?,through_owner_message_id:r.get(3)?,
                first_row_id:r.get(4)?,last_row_id:r.get(5)?,final_message_id:r.get(6)?,started_ms:r.get(7)?,ended_ms:r.get(8)?,outcome,model:r.get(10)?,role:r.get(11)?,steering_count:r.get(12)?,last_steering_id:r.get(13)?,member_count:r.get(14)?,tool_count:r.get(15)?}))
        }).map_err(err)?;
        rows.collect::<rusqlite::Result<_>>().map_err(err)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::pool::Credentials as RuntimeCredentials;
    fn worker(s:&Store,chat:&str)->RuntimeCredentials {
        let run=Uuid::new_v4().to_string();
        s.queue_pool_launch(&run,Some(chat),None,"gpt-6.2-sol","worker",20).unwrap();
        let handoff=s.pool_handoff(&run).unwrap();
        let invite=handoff["invitation"].as_str().unwrap();
        s.ack_pool_launch(&run,invite,true).unwrap();
        s.connect_pool_runtime_fixture(&run,invite).unwrap()
    }
    fn input(s:&Store,w:&RuntimeCredentials,text:&str)->i64 {
        let a=w.assignment.as_ref().unwrap();
        let mid=s.send_user_composed_to(&a.chat_id,Some(&a.id),text,&[],None).unwrap();
        s.managed_inbox(&w.run_id,&w.runtime_token,&a.id).unwrap();
        s.ack_managed_message(&w.run_id,&w.runtime_token,&a.id,mid).unwrap();
        mid
    }

    #[test]
    fn exact_pass_members_steering_final_and_pending_other_chat(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Pass fixture",true).unwrap();
        let separate=s.create_pool_chat("Other fixture",false).unwrap();
        let w=worker(&s,&chat);let other=worker(&s,&separate);
        let a=w.assignment.as_ref().unwrap();
        let another=other.assignment.as_ref().unwrap();
        let m=input(&s,&w,"Initial task");
        let p=s.send_pool_message(&w.run_id,&w.runtime_token,&a.id,"Progress","progress","intermediate").unwrap();
        let before=s.agent_passes_for_rows(&chat,&[m,p]).unwrap();
        assert_eq!(before.len(),1);
        assert!(before[&p].ended_ms.is_none());
        let next=input(&s,&w,"Steer this pass");
        let foreign=input(&s,&other,"Separate task");
        let separate_progress=s.send_pool_message(&other.run_id,&other.runtime_token,&another.id,"Other progress","other","intermediate").unwrap();
        let second=s.send_pool_message(&w.run_id,&w.runtime_token,&a.id,"Second progress","progress2","intermediate").unwrap();
        let (final_id,_)=s.send_pool_composed_bound(&w.run_id,&w.runtime_token,&a.id,"Real final","final","final",None,Some(next)).unwrap();
        let after=s.agent_passes_for_rows(&chat,&[p,next,foreign,second,final_id,separate_progress]).unwrap();
        assert_eq!(after.len(),4);
        assert_eq!(after[&next].steering_count,1);
        assert_eq!(after[&next].last_steering_id,Some(next));
        assert!(after.values().all(|v|v.id==before[&p].id && v.ended_ms.is_some() && v.outcome=="completed"));
        assert_eq!(after[&p].first_row_id,Some(p));
        assert_eq!(after[&p].through_owner_message_id,next);
        assert_eq!(after[&p].final_message_id,Some(final_id));
        assert_eq!(after[&p].last_row_id,Some(final_id));
        assert!(s.agent_passes_for_rows(&separate,&[p,second,final_id]).unwrap().is_empty());
    }

    #[test]
    fn explicit_finish_without_visible_members_records_neutral_outcome(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=s.create_pool_chat("Silent fixture",true).unwrap();
        let w=worker(&s,&chat);
        let a=w.assignment.as_ref().unwrap();
        let mid=input(&s,&w,"Silent task");
        assert!(s.agent_passes_without_members(&chat,&[mid]).unwrap().is_empty());
        s.finish_pool_task(&w.run_id,&w.runtime_token,&a.id,mid).unwrap();
        let record=&s.agent_passes_without_members(&chat,&[mid]).unwrap()[&mid];
        assert_eq!(record.outcome,"completed");
        assert!(record.final_message_id.is_none());
        assert!(record.ended_ms.is_some_and(|end|end>=record.started_ms));
    }

    #[test]
    fn agent_pass_reopen_retains_finished_duration_and_does_not_count_crash_downtime(){
        let path=std::env::current_dir().unwrap().join("target").join(format!("public-pass-reopen-{}.sqlite3",Uuid::new_v4()));
        let s=Store::open_with_desktop(&path,true).unwrap();
        let done_chat=s.create_pool_chat("Finished",true).unwrap();
        let lost_chat=s.create_pool_chat("Interrupted",false).unwrap();
        let done=worker(&s,&done_chat);let lost=worker(&s,&lost_chat);
        let done_a=done.assignment.as_ref().unwrap();
        let lost_a=lost.assignment.as_ref().unwrap();
        let task=input(&s,&done,"First fixture task");
        let (answer,_)=s.send_pool_composed_bound(&done.run_id,&done.runtime_token,&done_a.id,"Verified final text","duration-final","final",None,Some(task)).unwrap();
        let initial=s.agent_passes_for_rows(&done_chat,&[answer]).unwrap()[&answer].clone();
        input(&s,&lost,"Second fixture task");
        let update=s.send_pool_message(&lost.run_id,&lost.runtime_token,&lost_a.id,"Printed before exit","reopen-progress","intermediate").unwrap();
        let record=s.agent_passes_for_rows(&lost_chat,&[update]).unwrap()[&update].clone();
        {
            let db=s.0.lock().unwrap();
            db.execute("UPDATE agent_passes SET observed_ms=?2 WHERE id=?1",params![record.id,record.started_ms+4321]).unwrap();
        }
        drop(s);
        let reopened=Store::open_with_desktop(&path,true).unwrap();
        let stable=&reopened.agent_passes_for_rows(&done_chat,&[answer]).unwrap()[&answer];
        assert_eq!(*stable,initial);
        let disconnected=&reopened.agent_passes_for_rows(&lost_chat,&[update]).unwrap()[&update];
        assert_eq!(disconnected.id,record.id);
        assert_eq!(disconnected.outcome,"disconnected");
        assert_eq!(disconnected.ended_ms,Some(record.started_ms+4321));
        assert!(reopened.history(&lost_chat).unwrap().iter().any(|m|m.id==update));
        drop(reopened);
        std::fs::remove_file(path).unwrap();
    }

}
