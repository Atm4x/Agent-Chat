use super::*;
use crate::attachments::ImageAttachment;

impl Store {
    /// V15 migrates the legacy payload rows under the existing schema
    /// transaction. Only exact owned bytes are exported; IDs, metadata and
    /// provenance are copied verbatim. At most one bounded old payload is in RAM.
    pub(super) fn upgrade_legacy_artifact_payloads(db:&Connection)->Result<()> {
        let has_image_bytes:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('message_images') WHERE name='bytes')",[],|r|r.get(0)).map_err(err)?;
        if has_image_bytes {
            // Renaming moves the attached history triggers with the old table.
            // Save their original SQL and re-create after replacing the table;
            // no migration-only invalidation or silent loss of live projection.
            let triggers={let mut q=db.prepare("SELECT sql FROM sqlite_schema WHERE type='trigger' AND tbl_name='message_images' ORDER BY name").map_err(err)?;
                q.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};
            db.execute_batch("ALTER TABLE message_images RENAME TO migration_v15_message_images;
                CREATE TABLE message_images(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
                    info TEXT NOT NULL,source_path TEXT NOT NULL,object_digest TEXT NOT NULL CHECK(length(object_digest)=64));").map_err(err)?;
            let mut last=i64::MIN;
            loop {
                let row:Option<(i64,String,String,Option<Vec<u8>>)>=db.query_row("SELECT message_id,info,source_path,CASE WHEN length(bytes)<=?2 THEN bytes END FROM migration_v15_message_images WHERE message_id>?1 ORDER BY message_id LIMIT 1",
                    params![last,crate::attachments::MAX_BYTES as i64],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional().map_err(err)?;
                let Some((mid,info,path,bytes))=row else{break};
                let bytes=bytes.ok_or("Stored image exceeds migration limit")?;
                let digest=Self::put_owned_artifact_object(db,&bytes)?;
                let metadata:crate::attachments::ImageInfo=from_json(&info)?;
                if metadata.sha256!=digest||metadata.size_bytes!=bytes.len(){return Err("Stored image metadata does not match owned bytes; migration retained original data".into());}
                db.execute("INSERT INTO message_images VALUES(?1,?2,?3,?4)",params![mid,info,path,digest]).map_err(err)?;last=mid;
            }
            // DROP old table removes its triggers, not the new image table.
            db.execute_batch("DROP TABLE migration_v15_message_images;").map_err(err)?;
            for sql in triggers {db.execute_batch(&sql).map_err(err)?;}
        }
        let has_document_content:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('pool_chat_documents') WHERE name='content')",[],|r|r.get(0)).map_err(err)?;
        if has_document_content {
            db.execute_batch("ALTER TABLE pool_chat_documents RENAME TO migration_v15_chat_documents;").map_err(err)?;
        }
        db.execute_batch("CREATE TABLE IF NOT EXISTS pool_chat_documents(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
            info TEXT NOT NULL,object_digest TEXT NOT NULL CHECK(length(object_digest)=64));").map_err(err)?;
        if has_document_content {
            let mut last=i64::MIN;
            loop {
                let row:Option<(i64,String,Option<Vec<u8>>)>=db.query_row("SELECT message_id,info,CASE WHEN length(content)<=65536 THEN content END FROM migration_v15_chat_documents WHERE message_id>?1 ORDER BY message_id LIMIT 1",[last],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(err)?;
                let Some((mid,info,bytes))=row else{break};
                let bytes=bytes.ok_or("Stored Markdown exceeds migration limit")?;
                let digest=Self::put_owned_artifact_object(db,&bytes)?;
                let metadata:super::pool_harness::DocumentInfo=from_json(&info)?;
                if metadata.sha256!=digest||metadata.size_bytes!=bytes.len(){return Err("Stored Markdown metadata does not match owned bytes; migration retained original data".into());}
                db.execute("INSERT INTO pool_chat_documents VALUES(?1,?2,?3)",params![mid,info,digest]).map_err(err)?;last=mid;
            }
            db.execute_batch("DROP TABLE migration_v15_chat_documents;").map_err(err)?;
        }
        Ok(())
    }
    fn existing_image(db: &Connection, id: &str, key: &str, path: &str, caption: &str, kind: &str) -> Result<Option<i64>> {
        let old: Option<(i64,String,String,Option<String>)> = db.query_row("SELECT m.id,m.text,coalesce(k.kind,'final'),i.source_path FROM messages m LEFT JOIN message_kinds k ON k.message_id=m.id LEFT JOIN message_images i ON i.message_id=m.id WHERE m.agent=?1 AND m.role='agent' AND m.request_id=?2",params![id,key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional().map_err(err)?;
        match old {
            None => Ok(None),
            Some((mid,text,prior_kind,Some(source))) if text == caption && prior_kind == kind && source == path => Ok(Some(mid)),
            Some(_) => Err("request_id collision (image)".into()),
        }
    }
    pub fn send_agent_image(&self,id:&str,t:&str,path:&str,caption:&str,key:&str,kind:&str)->Result<i64>{
        if !matches!(kind,"final"|"intermediate") || path.len()>32768 || key.is_empty() || key.len()>128 || caption.len()>65536 {return Err("Invalid image request".into());}
        let caption=if caption.trim().is_empty(){"Image attachment"}else{caption};
        let (target,epoch,root)={
            let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;
            if let Some(mid)=Self::existing_image(&db,id,key,path,caption,kind)? {return Ok(mid);}
            if !self.3.desktop{return Err("ACCESS_DENIED: local image import requires owner-enabled access".into());}
            let root=Self::effective_execution_root(&db,id)?;let root_text=root.to_str().ok_or("Invalid project path")?;
            let access=Self::effective_access_db(&db,id,root_text)?;
            if access.mode=="disabled"{return Err("ACCESS_DENIED: local image import requires owner-enabled read access".into());}
            if !Path::new(path).is_absolute(){return Err("An absolute local disk image path is required".into());}
            let target=crate::project_context::canonical_existing(Path::new(path))?;
            if !matches!(access.mode.as_str(),"host"|"host_parallel")&&!target.starts_with(&root){return Err("ACCESS_DENIED: image is outside project".into());}
            (target,access.epoch,root)
        };
        let attachment=crate::attachments::load(&target,false)?;
        let mut connection=self.0.lock().unwrap();let db=connection.transaction().map_err(err)?;
        Self::auth(&db,id,t)?;
        if let Some(mid)=Self::existing_image(&db,id,key,path,caption,kind)? {return Ok(mid);}
        if Self::effective_execution_root(&db,id)?!=root||Self::effective_access_db(&db,id,root.to_str().ok_or("Invalid project path")?)?.epoch!=epoch{return Err("ACCESS_DENIED: image access changed during import".into());}
        Self::check_diff_refs(&db,id,caption)?;
        Self::check_attachment_refs(&db,id,caption)?;
        let mid=Self::append(&db,id,"agent",caption,key)?;
        Self::insert_image(&db,mid,path,&attachment)?;
        db.execute("INSERT INTO message_kinds(message_id,kind) VALUES(?1,?2)",params![mid,kind]).map_err(err)?;
        db.commit().map_err(err)?;
        if kind=="final" {self.4.lock().unwrap().remove(t);}
        self.2.notify_waiters();Ok(mid)
    }
    pub fn image_target(&self,id:&str)->Result<String>{
        self.0.lock().unwrap().query_row("SELECT resume FROM agents WHERE id=?1",[id],|r|r.get(0)).map_err(err)
    }
    #[cfg(test)]
    pub fn send_user_image(&self,id:&str,target:&str,path:&Path)->Result<i64>{
        let attachment=crate::attachments::load(path,true)?;
        let source=attachment.info.local_path.as_deref().ok_or("Missing path")?;
        let text=format!("Image attached: {}\nLocal path: {}\nSHA-256: {}",attachment.info.name,source,attachment.info.sha256);
        self.send_user_composed(id,&text,&[],Some((target,&attachment)))
    }
    pub(super) fn insert_image(db:&Connection,mid:i64,path:&str,attachment:&ImageAttachment)->Result<()>{
        let digest=Self::put_owned_artifact_object(db,&attachment.bytes)?;
        if digest!=attachment.info.sha256||attachment.bytes.len()!=attachment.info.size_bytes{return Err("Invalid image metadata".into());}
        db.execute("INSERT INTO message_images(message_id,info,source_path,object_digest) VALUES(?1,?2,?3,?4)",params![mid,json(&attachment.info)?,path,digest]).map_err(err)?;Ok(())
    }
    pub(super) fn check_attachment_ref(db: &Connection, id: &str, spec: &crate::image_comparison::ComparisonSpec) -> Result<()> {
        spec.validate()?;
        let count:i64=db.query_row("SELECT count(*) FROM message_images i JOIN messages m ON m.id=i.message_id WHERE m.agent=?1 AND m.id IN (?2,?3)",params![id,spec.before_message_id,spec.after_message_id],|r|r.get(0)).map_err(err)?;
        if count!=2{return Err("Image attachment missing or not owned by this chat".into());}Ok(())
    }
    pub(super) fn check_attachment_refs(db: &Connection, id: &str, text: &str) -> Result<()> {
        let refs=crate::message_format::attachment_references(text);
        if refs.len()>4{return Err("At most four image comparisons per message".into());}
        for (_,spec) in refs {Self::check_attachment_ref(db,id,&spec)?;}Ok(())
    }
    #[cfg(any(feature="desktop",test))]
    pub fn comparison_images(&self,message:i64,spec:&crate::image_comparison::ComparisonSpec)->Result<[ImageAttachment;2]> {
        spec.validate()?;
        let db=self.0.lock().unwrap();
        let load=|mid:i64|->Result<ImageAttachment>{
            let (info,digest):(String,String)=db.query_row("SELECT i.info,i.object_digest FROM message_images i JOIN messages src ON src.id=i.message_id JOIN messages dst ON dst.agent=src.agent WHERE dst.id=?1 AND dst.role='agent' AND src.id=?2 AND src.id<dst.id",params![message,mid],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?.ok_or("Image attachment missing or not owned by this chat")?;
            Self::read_legacy_image_object(&db,&info,&digest)
        };
        Ok([load(spec.before_message_id)?,load(spec.after_message_id)?])
    }
    pub(crate) fn user_message_image(&self,id:&str,t:&str,mid:i64)->Result<ImageAttachment>{
        let db=self.0.lock().unwrap();Self::auth(&db,id,t)?;
        let (info,digest):(String,String)=db.query_row("SELECT i.info,i.object_digest FROM message_images i JOIN messages m ON m.id=i.message_id WHERE m.agent=?1 AND m.id=?2 AND m.role='user'",params![id,mid],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?.ok_or("User image not found in this conversation")?;
        Self::read_legacy_image_object(&db,&info,&digest)
    }
    pub(super) fn read_legacy_image_object(db:&Connection,raw_info:&str,digest:&str)->Result<ImageAttachment>{
        let info:crate::attachments::ImageInfo=from_json(raw_info)?;
        if info.sha256!=digest||info.size_bytes>crate::attachments::MAX_BYTES{return Err("Invalid stored image metadata".into());}
        let bytes=Self::read_owned_artifact_object(db,digest,crate::attachments::MAX_BYTES)?;
        if bytes.len()!=info.size_bytes{return Err("Invalid stored image size".into());}
        Ok(ImageAttachment{info,bytes})
    }
    pub fn image_bytes(&self,mid:i64)->Result<Vec<u8>>{
        let db=self.0.lock().unwrap();
        let (info,digest):(String,String)=db.query_row("SELECT info,object_digest FROM message_images WHERE message_id=?1",[mid],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
        Ok(Self::read_legacy_image_object(&db,&info,&digest)?.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature="desktop")]
    #[test]
    fn v15_legacy_image_document_payloads_preserve_ids_bytes_and_history_triggers(){
        let root=std::env::current_dir().unwrap().join("target").join(format!("legacy-artifact-v15-{}",Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let path=root.join("fixture.sqlite3");
        let image=crate::attachments::fixture();
        let document=DocumentPayload{name:"legacy.md".into(),markdown:"# Synthetic legacy\r\nexact bytes".into()};
        let doc_info=document.info().unwrap();
        let (chat,other,image_mid,doc_mid)={
            let s=Store::open_with_desktop(&path,true).unwrap();
            let chat=s.create_pool_chat("Synthetic legacy payloads",false).unwrap();
            let other=s.create_pool_chat("Other chat",false).unwrap();
            let (_,worker)=s.connect_fresh_worker("fixture",None,None,None).unwrap();
            let assignment=s.assign_pool_runtime(&worker.run_id,&chat).unwrap();
            let db=s.0.lock().unwrap();
            let image_mid=Store::append(&db,&chat,"user","Legacy photo","fixture-photo").unwrap();
            let doc_mid=Store::append(&db,&chat,"agent","Legacy reply","fixture-doc").unwrap();
            db.execute("INSERT INTO pool_message_origin(message_id,run_id,assignment_id,model,role,source) VALUES(?1,?2,?3,'fixture','worker','managed_mcp')",params![doc_mid,worker.run_id,assignment.id]).unwrap();
            // Recreate the actual pre-V15 column types and image projection
            // triggers. The old fixture contains payloads only inside SQLite.
            let triggers={let mut q=db.prepare("SELECT sql FROM sqlite_schema WHERE type='trigger' AND tbl_name='message_images' ORDER BY name").unwrap();
                q.query_map([],|r|r.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()};
            assert_eq!(triggers.len(),3);
            db.execute_batch("DROP VIEW artifact_catalog; DROP TABLE message_images; DROP TABLE pool_chat_documents;
                CREATE TABLE message_images(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
                    info TEXT NOT NULL,source_path TEXT NOT NULL,bytes BLOB NOT NULL);
                CREATE TABLE pool_chat_documents(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
                    info TEXT NOT NULL,content BLOB NOT NULL CHECK(length(content) BETWEEN 1 AND 65536));
                DELETE FROM schema_migrations WHERE version>=15;").unwrap();
            for sql in triggers {db.execute_batch(&sql).unwrap();}
            db.execute("INSERT INTO message_images VALUES(?1,?2,'synthetic-nonexistent-source',?3)",params![image_mid,json(&image.info).unwrap(),image.bytes]).unwrap();
            db.execute("INSERT INTO pool_chat_documents VALUES(?1,?2,?3)",params![doc_mid,json(&doc_info).unwrap(),document.markdown.as_bytes()]).unwrap();
            (chat,other,image_mid,doc_mid)
        };
        let check=|s:&Store|{
            let blobs=s.list_chat_artifacts(&chat).unwrap();
            assert_eq!(blobs.len(),2);
            assert_eq!(s.image_bytes(image_mid).unwrap(),image.bytes);
            assert_eq!(s.desktop_pool_document(&chat,doc_mid).unwrap(),(doc_info.clone(),document.markdown.as_bytes().to_vec()));
            assert!(s.desktop_pool_document(&other,doc_mid).is_err());
            for (id,original) in [(format!("message-image:{image_mid}"),image.bytes.as_slice()),(format!("reply-document:{doc_mid}"),document.markdown.as_bytes())]{
                assert_eq!(s.chat_artifact_blob(&chat,&id).unwrap().1,original);
                assert!(s.chat_artifact_blob(&other,&id).is_err());
            }
            let history=s.history(&chat).unwrap();
            assert_eq!(history.iter().find(|m|m.id==image_mid).unwrap().image.as_ref(),Some(&image.info));
            assert_eq!(history.iter().find(|m|m.id==doc_mid).unwrap().document.as_ref(),Some(&doc_info));
            let db=s.0.lock().unwrap();
            assert_eq!(db.query_row("SELECT count(*) FROM schema_migrations WHERE version=15",[],|r|r.get::<_,i64>(0)).unwrap(),1);
            assert_eq!(db.query_row("SELECT count(*) FROM pragma_table_info('message_images') WHERE name='bytes'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
            assert_eq!(db.query_row("SELECT count(*) FROM pragma_table_info('pool_chat_documents') WHERE name='content'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
            assert_eq!(db.query_row("SELECT count(*) FROM sqlite_schema WHERE type='trigger' AND tbl_name='message_images'",[],|r|r.get::<_,i64>(0)).unwrap(),3);
            Store::persist_pool_document(&db,&chat,doc_mid,Some(&document),true).unwrap();
            let different=DocumentPayload{name:document.name.clone(),markdown:"different".into()};
            assert!(Store::persist_pool_document(&db,&chat,doc_mid,Some(&different),true).is_err());
        };
        {let s=Store::open_with_desktop(&path,true).unwrap();check(&s);}
        {let s=Store::open_with_desktop(&path,true).unwrap();check(&s);}
        // Exact synthetic fixture only; no recursive removal.
        std::fs::remove_file(&path).unwrap();
        let objects=root.join("fixture.sqlite3.artifacts");
        for digest in [&image.info.sha256,&doc_info.sha256]{std::fs::remove_file(objects.join(format!("{digest}.blob"))).unwrap();}
        let _=std::fs::remove_dir(&objects);let _=std::fs::remove_dir(&root);
    }
    #[test]
    fn composed_clipboard_image_is_atomic_scoped_and_pathless() {
        let db_path=std::env::temp_dir().join(format!("ac-clipboard-{}.sqlite3",Uuid::new_v4()));
        let s=Store::open_with_desktop(&db_path,true).unwrap();
        let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();
        let fixture=crate::attachments::fixture();
        let path=std::env::temp_dir().join("does not have to exist.zip").to_str().unwrap().to_owned();
        assert!(s.send_user_composed("a","caption",&[path.clone()],Some(("wrong-resume",&fixture))).is_err());
        assert!(s.history("a").unwrap().is_empty());
        let mid=s.send_user_composed("a","caption",&[path.clone()],Some((&a.resume_token,&fixture))).unwrap();
        let page=s.inbox_page("a",&a.session_token,None,32,None,true).unwrap();
        let msg=&page["messages"][0];assert_eq!(msg["message_id"],mid);assert_eq!(msg["content"][0]["text"],"caption");assert_eq!(msg["attachments"],serde_json::json!([path]));assert!(msg["image"]["local_path"].is_null());assert_eq!(msg["image"]["sha256"],fixture.info.sha256);
        assert_eq!(s.user_message_image("a",&a.session_token,mid).unwrap().bytes,fixture.bytes);
        assert!(s.user_message_image("b",&b.session_token,mid).is_err());assert!(s.user_message_image("a",&b.session_token,mid).is_err());
        assert!(s.inbox_page("b",&b.session_token,None,32,None,true).unwrap()["messages"].as_array().unwrap().is_empty());
        let image_only=s.send_user_composed("a","",&[],Some((&a.resume_token,&fixture))).unwrap();assert_eq!(s.history("a").unwrap().last().unwrap().text,"");
        drop(s);let s=Store::open(&db_path).unwrap();let a=s.connect("a","A",Some(&a.resume_token)).unwrap();
        assert_eq!(s.user_message_image("a",&a.session_token,image_only).unwrap().info,fixture.info);
        s.delete_chat("a").unwrap();assert!(s.image_bytes(mid).is_err());assert!(s.image_bytes(image_only).is_err());
        drop(s);let _=std::fs::remove_file(db_path);
    }
    #[test]
    fn comparison_admission_scope_and_restart() {
        let db_path=std::env::temp_dir().join(format!("ac-comparison-{}.sqlite3",Uuid::new_v4()));
        let s=Store::open_with_desktop(&db_path,true).unwrap();
        let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();
        let path=std::env::temp_dir().join(format!("ac-image-{}.png",Uuid::new_v4()));
        let fixture=crate::attachments::fixture();std::fs::write(&path,&fixture.bytes).unwrap();
        for id in ["a","b"]{s.set_project_root(id,Some(path.parent().unwrap())).unwrap();s.set_execution_access(id,"read").unwrap();}
        let before=s.send_agent_image("a",&a.session_token,path.to_str().unwrap(),"before","before","intermediate").unwrap();
        let after=s.send_user_image("a",&a.resume_token,&path).unwrap();
        let foreign=s.send_agent_image("b",&b.session_token,path.to_str().unwrap(),"foreign","foreign","final").unwrap();
        let ordinary=s.send_agent_kind("a",&a.session_token,"Not an image","plain","intermediate").unwrap();
        let fence=|x:i64,y:i64|format!("```agent-ui\n{{\"type\":\"image_comparison\",\"spec\":{{\"before_message_id\":{x},\"after_message_id\":{y}}}}}\n```");
        let text=fence(before,after);
        let spec=crate::message_format::attachment_references(&text).pop().unwrap().1;
        assert!(s.validate_message("a",&a.session_token,&text).unwrap().valid);
        assert!(!s.validate_message("b",&b.session_token,&text).unwrap().valid);
        assert!(s.send_agent_kind("b",&b.session_token,&text,"cross","final").is_err());
        let markup=format!("```agent-ui\n<ImageComparison spec={{{{before_message_id:{before},after_message_id:{after}}}}}/>\n```");
        assert!(s.validate_message("a",&a.session_token,&markup).unwrap().valid);assert!(!s.validate_message("b",&b.session_token,&markup).unwrap().valid);
        assert!(s.send_agent_kind("b",&b.session_token,&markup,"markup-cross","final").is_err());assert!(s.send_agent_kind("a",&a.session_token,&markup,"markup-owned","final").is_ok());
        let modern=markup.replace("<ImageComparison","ui; <ImageComparison");assert!(s.validate_message("a",&a.session_token,&modern).unwrap().valid);assert!(!s.validate_message("b",&b.session_token,&modern).unwrap().valid);assert!(s.send_agent_kind("b",&b.session_token,&modern,"modern-cross","final").is_err());
        for (i,bad) in [fence(before,foreign),fence(before,ordinary),fence(before,i64::MAX),text.replace("image_comparison",r"image\u005fcomparison").replace(&format!("\"after_message_id\":{after}"),&format!("\"after_message_id\":{foreign}")),vec![text.clone();5].join("\n\n")].iter().enumerate(){
            assert!(!s.validate_message("a",&a.session_token,bad).unwrap().valid,"{bad}");
            assert!(s.send_agent_kind("a",&a.session_token,bad,&format!("bad-{i}"),"final").is_err());
        }
        assert!(s.send_agent_image("a",&a.session_token,path.to_str().unwrap(),&fence(before,foreign),"bad-caption","final").is_err());
        std::fs::remove_file(&path).unwrap();
        let mid=s.send_agent_kind("a",&a.session_token,&text,"compare","final").unwrap();
        assert_eq!(s.send_agent_kind("a",&a.session_token,&text,"compare","final").unwrap(),mid);
        let photos=s.comparison_images(mid,&spec).unwrap();assert_eq!(photos[0].bytes,fixture.bytes);assert_eq!(photos[1].bytes,fixture.bytes);
        assert!(s.comparison_images(before,&spec).is_err());assert!(s.comparison_images(after,&spec).is_err());assert!(s.comparison_images(foreign,&spec).is_err());
        drop(s);let s=Store::open(&db_path).unwrap();assert_eq!(s.comparison_images(mid,&spec).unwrap()[1].info.sha256,fixture.info.sha256);
        s.delete_chat("a").unwrap();assert!(s.comparison_images(mid,&spec).is_err());assert!(s.image_bytes(foreign).is_ok());
        drop(s);let _=std::fs::remove_file(db_path);
    }
    #[test]
    fn image_snapshot_retry_and_delete(){
        let s=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();let a=s.connect("a","A",None).unwrap();let b=s.connect("b","B",None).unwrap();
        let path=std::env::temp_dir().join(format!("ac-{}.png",Uuid::new_v4()));let fixture=crate::attachments::fixture();std::fs::write(&path,&fixture.bytes).unwrap();let p=path.to_str().unwrap();
        s.set_project_root("a",Some(path.parent().unwrap())).unwrap();s.set_execution_access("a","read").unwrap();
        assert!(s.send_agent_image("a",&b.session_token,p,"caption","key","final").is_err());
        let mid=s.send_agent_image("a",&a.session_token,p,"caption","key","final").unwrap();
        let user=s.send_user_image("a",&a.resume_token,&path).unwrap();
        let m=s.pull("a",&a.session_token,0).unwrap().unwrap();assert_eq!(m.id,user);assert!(m.image.unwrap().local_path.is_some());assert!(s.pull("b",&b.session_token,0).unwrap().is_none());
        std::fs::remove_file(&path).unwrap();
        assert_eq!(s.send_agent_image("a",&a.session_token,p,"caption","key","final").unwrap(),mid);
        assert!(s.send_agent_image("a",&a.session_token,p,"different","key","final").is_err());assert!(s.send_agent_kind("a",&a.session_token,"caption","key","final").is_err());
        assert_eq!(s.image_bytes(mid).unwrap(),fixture.bytes);assert_eq!(s.history("a").unwrap().len(),2);assert!(s.history("a").unwrap()[0].image.as_ref().unwrap().local_path.is_none());
        s.delete_chat("a").unwrap();assert!(s.image_bytes(mid).is_err());assert!(s.image_bytes(user).is_err());
    }
}
