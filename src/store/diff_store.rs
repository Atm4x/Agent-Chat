//! Immutable, chat-scoped Git review snapshots. No external I/O on validation or rendering.
use super::*;
use crate::workspace_model::{DiffSpec,valid_snapshot_id};
#[cfg(any(feature="desktop",test))]
use crate::workspace_model::{DiffFile,ReviewManifest};
const MAX_PAYLOAD: usize = 5 * 1024 * 1024;
const MAX_CHAT_BYTES: i64 = 64 * 1024 * 1024;
const MAX_CHAT_SNAPSHOTS: i64 = 256;

impl Store {
    pub fn save_diff_snapshot(&self,id:&str,t:&str,spec:&DiffSpec)->Result<String>{
        spec.validate_snapshot()?;
        let manifest=json(&spec.manifest()?)?;
        let payload=json(spec)?;
        if payload.len()>MAX_PAYLOAD{return Err("Serialized diff snapshot exceeds 5 MiB".into());}
        let digest=ring::digest::digest(&ring::digest::SHA256,payload.as_bytes());
        let key=digest.as_ref().iter().map(|b|format!("{b:02x}")).collect::<String>();
        let mut connection=self.0.lock().unwrap();let db=connection.transaction().map_err(err)?;Self::auth(&db,id,t)?;
        let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM diff_snapshots WHERE agent=?1 AND snapshot_id=?2)",params![id,key],|r|r.get(0)).map_err(err)?;
        if !exists{
            let (count,bytes):(i64,i64)=db.query_row("SELECT count(*),coalesce(sum(total_bytes),0) FROM diff_snapshots WHERE agent=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
            if count>=MAX_CHAT_SNAPSHOTS||bytes+payload.len() as i64>MAX_CHAT_BYTES{return Err("Chat diff snapshot storage quota exceeded (256 snapshots / 64 MiB)".into());}
            db.execute("INSERT INTO diff_snapshots(agent,snapshot_id,manifest,total_bytes) VALUES(?1,?2,?3,?4)",params![id,key,manifest,payload.len() as i64]).map_err(err)?;
            let mut insert=db.prepare("INSERT INTO diff_snapshot_files(agent,snapshot_id,ordinal,payload) VALUES(?1,?2,?3,?4)").map_err(err)?;
            for (i,file) in spec.files.iter().enumerate(){insert.execute(params![id,key,i as i64,json(file)?]).map_err(err)?;}
        }
        db.commit().map_err(err)?;Ok(key)
    }
    pub(super) fn check_diff_refs(db:&Connection,id:&str,text:&str)->Result<()> {
        let refs=crate::message_format::diff_references(text);
        if refs.len()>4{return Err("At most four diff snapshots per message".into());}
        for (_,key) in refs {Self::check_diff_ref(db,id,&key)?;}Ok(())
    }
    fn check_diff_ref(db:&Connection,id:&str,key:&str)->Result<()> {
        if !valid_snapshot_id(key)||!db.query_row("SELECT EXISTS(SELECT 1 FROM diff_snapshots WHERE agent=?1 AND snapshot_id=?2)",params![id,key],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("Diff snapshot missing or not owned by this chat".into());}Ok(())
    }
    pub fn validate_message(&self,id:&str,t:&str,text:&str)->Result<crate::message_format::Validation>{
        let mut report=crate::message_format::validate(text);
        let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;
        let refs=crate::message_format::diff_references(text);
        if refs.len()>4{report.diagnostics.push(crate::message_format::Diagnostic{line:1,message:"At most four diff snapshots per message".into()});}
        for (line,key) in refs{if let Err(message)=Self::check_diff_ref(&db,id,&key){report.diagnostics.push(crate::message_format::Diagnostic{line,message});}}
        let attachments=crate::message_format::attachment_references(text);
        if attachments.len()>4{report.diagnostics.push(crate::message_format::Diagnostic{line:1,message:"At most four image comparisons per message".into()});}
        for (line,spec) in attachments{if let Err(message)=Self::check_attachment_ref(&db,id,&spec){report.diagnostics.push(crate::message_format::Diagnostic{line,message});}}
        report.valid=report.diagnostics.is_empty();Ok(report)
    }
    #[cfg(any(feature="desktop",test))]
    pub fn message_diff_manifest(&self,message:i64,key:&str)->Result<ReviewManifest>{
        if !valid_snapshot_id(key){return Err("Invalid diff snapshot ID".into());}
        let payload:String=self.0.lock().unwrap().query_row("SELECT s.manifest FROM diff_snapshots s JOIN messages m ON m.agent=s.agent WHERE m.id=?1 AND m.role='agent' AND s.snapshot_id=?2",params![message,key],|r|r.get(0)).optional().map_err(err)?.ok_or("Diff snapshot missing or not owned by this chat")?;
        if payload.len()>MAX_PAYLOAD{return Err("Invalid stored diff manifest size".into());}from_json(&payload)
    }
    #[cfg(any(feature="desktop",test))]
    pub fn message_diff_file(&self,message:i64,key:&str,index:usize)->Result<DiffFile>{
        if !valid_snapshot_id(key)||index>=crate::workspace_model::SNAPSHOT_MAX_FILES{return Err("Invalid diff snapshot file".into());}
        let payload:String=self.0.lock().unwrap().query_row("SELECT f.payload FROM diff_snapshot_files f JOIN messages m ON m.agent=f.agent WHERE m.id=?1 AND m.role='agent' AND f.snapshot_id=?2 AND f.ordinal=?3",params![message,key,index as i64],|r|r.get(0)).optional().map_err(err)?.ok_or("Diff snapshot file missing or not owned by this chat")?;
        if payload.len()>MAX_PAYLOAD{return Err("Invalid stored diff file size".into());}from_json(&payload)
    }
}
#[cfg(test)]mod tests{
use super::*;
#[test]fn immutable_large_review_scoped_and_persistent(){
 let path=std::env::temp_dir().join(format!("ac-diff-{}.sqlite3",Uuid::new_v4()));
 let s=Store::open(&path).unwrap();let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();
 let raw=format!("diff --git a/a b/a\nnew file mode 100644\n--- /dev/null\n+++ b/a\n@@ -0,0 +1,10000 @@\n{}","+abcdefghij\n".repeat(10000));
 let mut spec=crate::workspace_model::import_snapshot_patch("Large",None,&raw).unwrap();assert!(spec.validate().is_err());
 spec.attach_notes(vec![crate::workspace_model::ImportNote{path:"a".into(),side:crate::workspace_model::ReviewSide::New,line:10000,text:"last".into()}]).unwrap();
 let key=s.save_diff_snapshot("a",&a.session_token,&spec).unwrap();assert_eq!(s.save_diff_snapshot("a",&a.session_token,&spec).unwrap(),key);
 let text=format!("```agent-ui\n{{\"type\":\"diff_ref\",\"snapshot_id\":\"{key}\"}}\n```");
 assert!(s.validate_message("a",&a.session_token,&text).unwrap().valid);assert!(!s.validate_message("b",&b.session_token,&text).unwrap().valid);
 assert!(s.send_agent_kind("b",&b.session_token,&text,"bad","final").is_err());
 let markup=format!("```agent-ui\n<DiffRef snapshot_id=\"{key}\"/>\n```");
 assert!(s.validate_message("a",&a.session_token,&markup).unwrap().valid);assert!(!s.validate_message("b",&b.session_token,&markup).unwrap().valid);
 assert!(s.send_agent_kind("b",&b.session_token,&markup,"markup-foreign","final").is_err());assert!(s.send_agent_kind("a",&a.session_token,&markup,"markup-owned","final").is_ok());
 let modern=format!("```agent-ui\nui; <DiffRef snapshotId=\"{key}\"/>\n```");assert!(s.validate_message("a",&a.session_token,&modern).unwrap().valid);assert!(!s.validate_message("b",&b.session_token,&modern).unwrap().valid);assert!(s.send_agent_kind("b",&b.session_token,&modern,"modern-foreign","final").is_err());
 assert!(s.send_agent_kind("b",&b.session_token,&text.replace("diff_ref",r"diff\u005fref"),"escaped","final").is_err());
 let too_many=vec![text.clone();5].join("\n\n");assert!(!s.validate_message("a",&a.session_token,&too_many).unwrap().valid);assert!(s.send_agent_kind("a",&a.session_token,&too_many,"too-many","final").is_err());
 let mid=s.send_agent_kind("a",&a.session_token,&text,"good","final").unwrap();assert_eq!(s.message_diff_manifest(mid,&key).unwrap().files[0].additions,10000);assert!(s.message_diff_file(mid,&key,1).is_err());assert_eq!(s.message_diff_file(mid,&key,0).unwrap().notes[0].line,10000);
 let other=s.send_agent_kind("b",&b.session_token,"hello","other","final").unwrap();assert!(s.message_diff_manifest(other,&key).is_err()&&s.message_diff_file(other,&key,0).is_err());
 drop(s);let s=Store::open(&path).unwrap();assert_eq!(s.message_diff_file(mid,&key,0).unwrap().patch,spec.files[0].patch);s.delete_chat("a").unwrap();assert!(s.message_diff_manifest(mid,&key).is_err()&&s.message_diff_file(mid,&key,0).is_err());assert_eq!(s.0.lock().unwrap().query_row("SELECT count(*) FROM diff_snapshots",[],|r|r.get::<_,i64>(0)).unwrap(),0);assert_eq!(s.0.lock().unwrap().query_row("SELECT count(*) FROM diff_snapshot_files",[],|r|r.get::<_,i64>(0)).unwrap(),0);drop(s);let _=std::fs::remove_file(path);
}

#[test]
fn review_worker_reads_only_the_requested_chat_snapshot() {
    use crate::review_jobs::{Completion, ReviewJobs};
    use std::time::{Duration, Instant};
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let owner = store.connect("owner", "Owner", None).unwrap();
    let foreign = store.connect("foreign", "Foreign", None).unwrap();
    let raw = format!("diff --git a/a.rs b/a.rs\nnew file mode 100644\n--- /dev/null\n+++ b/a.rs\n@@ -0,0 +1,30000 @@\n{}", "+let x = 1;\n".repeat(30000));
    let spec = crate::workspace_model::import_snapshot_patch("Worker", None, &raw).unwrap();
    let snapshot = store.save_diff_snapshot("owner", &owner.session_token, &spec).unwrap();
    let mid = store.send_agent("owner", &owner.session_token, "owned", "worker-owned").unwrap();
    let other = store.send_agent("foreign", &foreign.session_token, "other", "worker-foreign").unwrap();
    let mut jobs = ReviewJobs::<i64, (String, usize)>::default();
    let complete = |jobs: &mut ReviewJobs<i64, (String, usize)>| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(done) = jobs.poll() { return done; }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    for (message, valid) in [(mid, true), (other, false), (mid, true)] {
        let reader = store.clone();
        let id = snapshot.clone();
        assert!(jobs.start(message, move || {
            let file = reader.message_diff_file(message, &id, 0)?;
            let rows = file.parse()?.additions;
            Ok((file.patch, rows))
        }).unwrap());
        match complete(&mut jobs) {
            Completion::Finished(id, Ok((patch, 30000))) if valid => {
                assert_eq!(id, message);
                assert_eq!(patch, spec.files[0].patch);
            }
            Completion::Finished(id, Err(_)) if !valid => assert_eq!(id, message),
            _ => panic!("wrong worker result"),
        }
    }
}

}
