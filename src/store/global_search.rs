use super::{Connection, Result, Store, err, history_store::validate_search};
use rusqlite::{OpenFlags, params};
use std::{
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

pub(crate) const BATCH: usize = 24;
const TEXT_LIMIT: i64 = 256 * 1024;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SearchGroup {
    Messages,
    Tools,
    Artifacts,
}

#[derive(Clone, Debug)]
pub(crate) struct Hit {
    pub chat: String,
    pub name: String,
    pub id: i64,
    pub artifact: Option<String>,
    pub label: String,
    pub time: Option<String>,
    pub context: [String; 3],
}
pub(crate) struct Page {
    pub hits: Vec<Hit>,
    pub more: bool,
}

fn lower(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).collect()
}

fn context(body: &str, folded: &str) -> Option<[String; 3]> {
    let at = lower(body).find(folded)?;
    let end = at + folded.len();
    let mut offset = 0;
    let mut first = None;
    for (i, c) in body.char_indices() {
        let next = offset + c.to_lowercase().map(char::len_utf8).sum::<usize>();
        if next > at {
            first.get_or_insert(i);
        }
        if next >= end {
            let from = first?;
            let to = i + c.len_utf8();
            let start = body[..from]
                .char_indices()
                .rev()
                .nth(48)
                .map_or(0, |(n, c)| n + c.len_utf8());
            let finish = body[to..]
                .char_indices()
                .nth(88)
                .map_or(body.len(), |(n, _)| to + n);
            let one_line = |t: &str| t.replace(['\n', '\r', '\t'], " ");
            return Some([
                format!(
                    "{}{}",
                    if start > 0 { "…" } else { "" },
                    one_line(&body[start..from])
                ),
                one_line(&body[from..to]),
                format!(
                    "{}{}",
                    one_line(&body[to..finish]),
                    if finish < body.len() { "…" } else { "" }
                ),
            ]);
        }
        offset = next;
    }
    None
}

const MESSAGE: &str = "SELECT m.agent,a.name,m.id,NULL,m.role,m.text,
    (SELECT strftime('%Y-%m-%d %H:%M',sent_at,'unixepoch','localtime') FROM message_times WHERE message_id=m.id)
    FROM messages m
    JOIN agents a ON a.id=m.agent
    WHERE m.id<?1 AND (?2 IS NULL OR m.agent=?2)
    AND (?3 IS NULL OR m.id=?3)
    AND CASE WHEN ?4 THEN m.role='tool' ELSE m.role<>'tool' END
    AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=a.id)
    ORDER BY m.id DESC";
const ARTIFACTS: &str = "SELECT x.chat,a.name,coalesce(x.message_id,
    (SELECT max(l.message_id) FROM artifact_reply_links l JOIN messages m ON m.id=l.message_id
     WHERE l.artifact_id=x.id AND m.agent=x.chat),0),x.id,x.name,NULL,
    (SELECT strftime('%Y-%m-%d %H:%M',sent_at,'unixepoch','localtime') FROM message_times
     WHERE message_id=coalesce(x.message_id,(SELECT max(l.message_id) FROM artifact_reply_links l
         JOIN messages m ON m.id=l.message_id WHERE l.artifact_id=x.id AND m.agent=x.chat)))
    FROM artifact_catalog x JOIN agents a ON a.id=x.chat
    WHERE x.kind IN ('markdown','text') AND x.size<=?1
    AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=a.id)
    AND (?2 IS NULL OR x.chat=?2) AND (?3 IS NULL OR x.id=?3)
    AND (?4 IS NULL OR x.id<?4) ORDER BY x.id DESC";

pub(crate) fn search(
    db: &Connection,
    group: SearchGroup,
    phrase: &str,
    before: Option<&Hit>,
    exact: Option<&Hit>,
    mut cancelled: impl FnMut() -> bool,
) -> Result<Page> {
    let folded = lower(validate_search(phrase)?);
    let mut stmt = db
        .prepare(if group == SearchGroup::Artifacts {
            ARTIFACTS
        } else {
            MESSAGE
        })
        .map_err(err)?;
    let chat = exact.map(|x| x.chat.as_str());
    let mut rows = if group == SearchGroup::Artifacts {
        stmt.query(params![
            TEXT_LIMIT,
            chat,
            exact.and_then(|x| x.artifact.as_deref()),
            before.and_then(|x| x.artifact.as_deref())
        ])
    } else {
        stmt.query(params![
            before.map_or(i64::MAX, |x| x.id),
            chat,
            exact.map(|x| x.id),
            group == SearchGroup::Tools
        ])
    }
    .map_err(err)?;
    let mut hits = Vec::new();
    while let Some(row) = rows.next().map_err(err)? {
        if cancelled() {
            return Err("Search cancelled".into());
        }
        let result = if group == SearchGroup::Artifacts {
            // Only metadata is projected from the catalogue. The storage
            // layer reads at most TEXT_LIMIT verified bytes for this exact
            // chat/id, including a linked file only while its captured
            // identity/content still match. Missing/changed/unreadable/invalid
            // artifacts are skipped, never searched as replacement content.
            let chat: String = row.get(0).map_err(err)?;
            let id: String = row.get(3).map_err(err)?;
            let bytes = match Store::artifact_search_bytes(db, &chat, &id, TEXT_LIMIT as usize) {
                Ok(bytes) => bytes,
                Err(_) if cancelled() => return Err("Search cancelled".into()),
                Err(_) => continue,
            };
            if cancelled() { return Err("Search cancelled".into()); }
            std::str::from_utf8(&bytes).ok().and_then(|b| context(b, &folded))
        } else {
            let value = row.get_ref(5).map_err(err)?;
            let body = value.as_str().map_err(|e| e.to_string())?;
            if group == SearchGroup::Tools {
                let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
                let op = &v["operation"];
                [
                    op["command"].as_str(),
                    op["path"].as_str(),
                    op["kind"].as_str(),
                    v["stdout"].as_str(),
                    v["stderr"].as_str(),
                ]
                .into_iter()
                .flatten()
                .find_map(|s| context(s, &folded))
            } else {
                context(body, &folded)
            }
        };
        if let Some(context) = result {
            hits.push(Hit {
                chat: row.get(0).map_err(err)?,
                name: row.get(1).map_err(err)?,
                id: row.get(2).map_err(err)?,
                artifact: row.get(3).map_err(err)?,
                label: row.get(4).map_err(err)?,
                time: row.get(6).map_err(err)?,
                context,
            });
            if hits.len() > BATCH {
                break;
            }
        }
    }
    let more = hits.len() > BATCH;
    hits.truncate(BATCH);
    Ok(Page { hits, more })
}

struct Request {
    id: u64,
    group: SearchGroup,
    phrase: String,
    before: Option<Hit>,
    exact: Option<Hit>,
}
pub(crate) struct Reply {
    pub id: u64,
    pub result: Result<Page>,
}
#[derive(Default)]
struct Slot {
    request: Option<Request>,
    reply: Option<Reply>,
    stop: bool,
}
struct Mailbox {
    state: Mutex<Slot>,
    ready: Condvar,
    current: AtomicU64,
}
pub(crate) struct GlobalLane {
    box_: Arc<Mailbox>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Store {
    pub(crate) fn global_search_lane(&self) -> Result<GlobalLane> {
        let path = PathBuf::from(
            self.0
                .lock()
                .unwrap()
                .path()
                .filter(|s| !s.is_empty() && *s != ":memory:")
                .ok_or("Search requires a file-backed history")?,
        );
        GlobalLane::new(path, self.notifier())
    }
}
impl GlobalLane {
    fn new(path: PathBuf, notify: Arc<tokio::sync::Notify>) -> Result<Self> {
        let box_ = Arc::new(Mailbox {
            state: Mutex::new(Slot::default()),
            ready: Condvar::new(),
            current: AtomicU64::new(0),
        });
        let m = box_.clone();
        let worker = std::thread::Builder::new()
            .name("global-chat-search".into())
            .spawn(move || {
                let mut reader = None;
                loop {
                    let mut slot = m
                        .ready
                        .wait_while(m.state.lock().unwrap(), |s| !s.stop && s.request.is_none())
                        .unwrap();
                    if slot.stop {
                        break;
                    }
                    let r = slot.request.take().unwrap();
                    drop(slot);
                    let result = (|| {
                        if reader.is_none() {
                            let db = Connection::open_with_flags(
                                &path,
                                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
                            )
                            .map_err(err)?;
                            db.busy_timeout(Duration::from_millis(100)).map_err(err)?;
                            db.execute_batch("PRAGMA query_only=ON;").map_err(err)?;
                            reader = Some(db);
                        }
                        let db = reader.as_mut().unwrap();
                        let n = m.clone();
                        let id = r.id;
                        db.progress_handler(
                            1000,
                            Some(move || n.current.load(Ordering::Acquire) != id),
                        )
                        .map_err(err)?;
                        search(
                            db,
                            r.group,
                            &r.phrase,
                            r.before.as_ref(),
                            r.exact.as_ref(),
                            || m.current.load(Ordering::Acquire) != id,
                        )
                    })();
                    let mut slot = m.state.lock().unwrap();
                    if m.current.load(Ordering::Acquire) == r.id && !slot.stop {
                        slot.reply = Some(Reply { id: r.id, result });
                        notify.notify_one();
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            box_,
            worker: Some(worker),
        })
    }
    pub fn submit(
        &self,
        group: SearchGroup,
        phrase: String,
        before: Option<Hit>,
        exact: Option<Hit>,
    ) -> Result<u64> {
        validate_search(&phrase)?;
        let mut slot = self.box_.state.lock().unwrap();
        let id = self
            .box_
            .current
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        slot.reply = None;
        slot.request = Some(Request {
            id,
            group,
            phrase,
            before,
            exact,
        });
        self.box_.ready.notify_one();
        Ok(id)
    }
    pub fn take(&self) -> Option<Reply> {
        self.box_.state.lock().unwrap().reply.take()
    }
    pub fn cancel(&self) {
        let mut slot = self.box_.state.lock().unwrap();
        self.box_.current.fetch_add(1, Ordering::AcqRel);
        slot.reply = None;
        slot.request = None;
    }
}
impl Drop for GlobalLane {
    fn drop(&mut self) {
        self.cancel();
        self.box_.state.lock().unwrap().stop = true;
        self.box_.ready.notify_one();
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

impl Store {
    /// The exact asynchronous search above revalidates external file bytes
    /// on every reveal. This last UI-thread guard checks the catalog/chat
    /// still exists without doing filesystem work in the desktop mutex.
    pub(crate) fn global_hit_exists(&self, hit: &Hit) -> bool {
        let db = self.0.lock().unwrap();
        db.query_row("SELECT EXISTS(SELECT 1 FROM agents a WHERE a.id=?1
            AND NOT EXISTS(SELECT 1 FROM pool_deleted_chats d WHERE d.id=a.id)
            AND (?2=0 OR EXISTS(SELECT 1 FROM messages m WHERE m.id=?2 AND m.agent=a.id))
            AND (?3 IS NULL OR EXISTS(SELECT 1 FROM artifact_catalog x WHERE x.chat=a.id AND x.id=?3)))",
            params![hit.chat,hit.id,hit.artifact],|r|r.get(0)).unwrap_or(false)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::Instant};

    fn test(name: &str, f: impl FnOnce(&Store)) {
        let dir = PathBuf::from("target").join(format!(
            "global-search-test-{name}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        let store = Store::open_with_desktop(&dir.join("fixture.sqlite3"),true).unwrap();
        store.connect("a", "One", None).unwrap();
        store.connect("b", "Two", None).unwrap();
        f(&store);
        drop(store);
        let dir=dir.canonicalize().unwrap();
        let target=PathBuf::from("target").canonicalize().unwrap();
        assert_eq!(dir.parent(),Some(target.as_path()));
        assert!(dir.file_name().unwrap().to_string_lossy().starts_with("global-search-test-"));
        fs::remove_dir_all(&dir).unwrap();
    }
    fn await_reply(lane: &GlobalLane, id: u64) -> Page {
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            if let Some(reply) = lane.take() {
                assert_eq!(reply.id, id);
                return reply.result.unwrap();
            }
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn global_search_matches_old_unicode_fragments_and_only_visible_chats() {
        test("history", |store| {
            let old = store
                .send_user(
                    "a",
                    &format!("{}\nСтарая ФРАЗА\nEnd", "other long text\n".repeat(4_000)),
                )
                .unwrap();
            let newer = store.send_user("b", "Second chat: старая фраза").unwrap();
            store
                .0
                .lock()
                .unwrap()
                .execute("INSERT INTO pool_chats(id,archived) VALUES('b',1)", [])
                .unwrap();
            for i in 0..125 {
                store.send_user("a", &format!("Filler {i}")).unwrap();
            }
            let lane = store.global_search_lane().unwrap();
            let r = lane
                .submit(SearchGroup::Messages, "СТАРАЯ фраза".into(), None, None)
                .unwrap();
            let hit = await_reply(&lane, r).hits;
            assert_eq!(hit.iter().map(|h| h.id).collect::<Vec<_>>(), [newer, old]);
            assert_eq!(hit[1].context[1], "Старая ФРАЗА");
            let r = lane
                .submit(
                    SearchGroup::Messages,
                    "старая фраза".into(),
                    None,
                    Some(hit[1].clone()),
                )
                .unwrap();
            assert_eq!(await_reply(&lane, r).hits[0].chat, "a");
            store.delete_chat("a").unwrap();
            assert!(!store.global_hit_exists(&hit[1]));
            let r = lane
                .submit(
                    SearchGroup::Messages,
                    "старая фраза".into(),
                    None,
                    Some(hit[1].clone()),
                )
                .unwrap();
            assert!(await_reply(&lane, r).hits.is_empty());
            let r = lane
                .submit(SearchGroup::Messages, "старая фраза".into(), None, None)
                .unwrap();
            assert_eq!(await_reply(&lane, r).hits.len(), 1);
        });
    }

    #[test]
    fn global_search_pages_latest_data_and_cancels_superseded_work() {
        test("pages", |store| {
            for n in 0..(2 * BATCH + 3) {
                store
                    .send_user(if n % 2 == 0 { "a" } else { "b" }, &format!("Tagged {n}"))
                    .unwrap();
            }
            let lane = store.global_search_lane().unwrap();
            lane.submit(SearchGroup::Messages, "not present".into(), None, None)
                .unwrap();
            let r = lane
                .submit(SearchGroup::Messages, "tagged".into(), None, None)
                .unwrap();
            let first = await_reply(&lane, r);
            assert_eq!((first.hits.len(), first.more), (BATCH, true));
            let r = lane
                .submit(
                    SearchGroup::Messages,
                    "tagged".into(),
                    first.hits.last().cloned(),
                    None,
                )
                .unwrap();
            let second = await_reply(&lane, r);
            assert_eq!((second.hits.len(), second.more), (BATCH, true));
            assert!(second.hits.first().unwrap().id < first.hits.last().unwrap().id);
            let fresh = store.send_user("b", "TAGGED NEW").unwrap();
            let r = lane
                .submit(SearchGroup::Messages, "tagged".into(), None, None)
                .unwrap();
            assert_eq!(await_reply(&lane, r).hits[0].id, fresh);
        });
    }

    #[test]
    fn global_search_typed_tool_output_and_stored_text_only() {
        test("typed", |store| {
            store.send_user("a", "plain").unwrap();
            let owned=crate::store::ArtifactDraft::new("owned.txt","\u{043d}\u{0430}\u{0434}\u{043f}\u{0438}\u{0441}\u{044c} needle".as_bytes().to_vec()).unwrap();
            let suffix_text=crate::store::ArtifactDraft::new("source.bin",b"needle".to_vec()).unwrap();
            let opaque=crate::store::ArtifactDraft::new("fixture.bin",b"needle\x00\xff".to_vec()).unwrap();
            let invalid=crate::store::ArtifactDraft::new("fixture-invalid.txt",b"needle\xFF\xFE".to_vec()).unwrap();
            let mut large=b"needle".to_vec();
            large.resize(TEXT_LIMIT as usize+1,b'a');
            let large=crate::store::ArtifactDraft::new("large.txt",large).unwrap();
            store.send_user_composed_with_artifacts("a",None,"Fixture artifacts",&[],None,&[owned,suffix_text,opaque,invalid,large]).unwrap();
            let owned_id=store.list_chat_artifacts("a").unwrap().into_iter().find(|a|a.name=="owned.txt").unwrap().id;
            let db = store.0.lock().unwrap();
            db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES('b','tool',?1,'output')",
                [serde_json::json!({"stdout":"OUT tool witness","stderr":"error tool witness","token":"do-not-search-me"}).to_string()]).unwrap();
            let tool = search(&db, SearchGroup::Tools, "tool witness", None, None, || false).unwrap();
            assert_eq!(tool.hits[0].chat, "b");
            assert!(search(&db,SearchGroup::Tools,"do-not-search-me",None,None,||false).unwrap().hits.is_empty());
            assert!(search(&db,SearchGroup::Messages,"tool witness",None,None,||false).unwrap().hits.is_empty());
            let artifact=search(&db,SearchGroup::Artifacts,"NEEDLE",None,None,||false).unwrap();
            assert_eq!(artifact.hits.len(),2);
            let owned=artifact.hits.iter().find(|h|h.artifact.as_deref()==Some(owned_id.as_str())).unwrap();
            assert_eq!(owned.context[1],"needle");assert!(artifact.hits.iter().any(|h|h.label=="source.bin"));assert!(!artifact.hits.iter().any(|h|h.label=="fixture.bin"));
            assert!(Store::artifact_search_bytes(&db,"b",&owned_id,TEXT_LIMIT as usize).is_err());
        });
    }

    #[test]
    fn global_search_reference_files_are_revalidated_on_exact_reveal() {
        test("references",|store|{
            let directory={let db=store.0.lock().unwrap();PathBuf::from(db.path().unwrap()).parent().unwrap().to_owned()};
            let valid=directory.join("valid.md");
            let changed=directory.join("changed.md");
            let missing=directory.join("missing.md");
            for path in [&valid,&changed,&missing]{fs::write(path,b"Reference needle").unwrap();}
            let drafts=[&valid,&changed,&missing].into_iter().map(|p|crate::store::ArtifactDraft::from_path(p).unwrap()).collect::<Vec<_>>();
            store.send_user_composed_with_artifacts("a",None,"Local references",&[],None,&drafts).unwrap();
            let lane=store.global_search_lane().unwrap();
            let req=lane.submit(SearchGroup::Artifacts,"Needle".into(),None,None).unwrap();
            let initial=await_reply(&lane,req);
            assert_eq!(initial.hits.len(),3);
            let changed_hit=initial.hits.iter().find(|h|h.label=="changed.md").unwrap().clone();
            let missing_hit=initial.hits.iter().find(|h|h.label=="missing.md").unwrap().clone();
            // Same byte length: size-only checking cannot establish content.
            fs::write(&changed,b"Reference noodle").unwrap();
            fs::remove_file(&missing).unwrap();
            for stale in [changed_hit,missing_hit]{
                let req=lane.submit(SearchGroup::Artifacts,"Needle".into(),None,Some(stale)).unwrap();
                assert!(await_reply(&lane,req).hits.is_empty(),"stale search hit cannot be adopted");
            }
            let req=lane.submit(SearchGroup::Artifacts,"Needle".into(),None,None).unwrap();
            let result=await_reply(&lane,req);
            assert_eq!(result.hits.len(),1);
            assert_eq!(result.hits[0].label,"valid.md");
            let req=lane.submit(SearchGroup::Artifacts,"noodle".into(),None,None).unwrap();
            assert!(await_reply(&lane,req).hits.is_empty(),"changed reference must not search replacement bytes");
        });
    }
    #[test]
    fn global_search_includes_legacy_managed_document_and_exact_chat(){
        test("legacy-document",|store|{
            let chat=store.create_pool_chat("Legacy document fixture",false).unwrap();
            let (_,worker)=store.connect_fresh_worker("gpt-6.2-sol",None,None,None).unwrap();
            let assignment=store.assign_pool_runtime(&worker.run_id,&chat).unwrap();
            store.authorize_synthetic_owner_for_acceptance();
            let mid=store.send_user_composed_to(&chat,Some(&assignment.id),"Fixture task",&[],None).unwrap();
            store.managed_inbox(&worker.run_id,&worker.runtime_token,&assignment.id).unwrap();
            store.ack_managed_message(&worker.run_id,&worker.runtime_token,&assignment.id,mid).unwrap();
            let document=crate::store::DocumentPayload{name:"legacy.md".into(),markdown:"# Legacy search witness".into()};
            let (answer,_)=store.send_pool_composed_bound(&worker.run_id,&worker.runtime_token,&assignment.id,
                "Fixture final","legacy-search-fixture","final",Some(&document),Some(mid)).unwrap();
            let id=format!("reply-document:{answer}");
            let db=store.0.lock().unwrap();
            let page=search(&db,SearchGroup::Artifacts,"legacy search witness",None,None,||false).unwrap();
            assert_eq!(page.hits.len(),1);
            assert_eq!(page.hits[0].chat,chat);
            assert_eq!(page.hits[0].id,answer);
            assert_eq!(page.hits[0].artifact.as_deref(),Some(id.as_str()));
            assert!(Store::artifact_search_bytes(&db,"a",&id,TEXT_LIMIT as usize).is_err());
        });
    }

}
