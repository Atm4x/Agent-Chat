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
     WHERE l.artifact_id=x.id AND m.agent=x.chat),0),x.id,x.name,x.bytes,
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
            // Catalog includes older document snapshots; never opens source paths.
            let bytes = match row.get_ref(5).map_err(err)? {
                rusqlite::types::ValueRef::Blob(b) | rusqlite::types::ValueRef::Text(b) => b,
                _ => continue,
            };
            std::str::from_utf8(bytes)
                .ok()
                .and_then(|b| context(b, &folded))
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
        let store = Store::open(&dir.join("fixture.sqlite3")).unwrap();
        store.connect("a", "One", None).unwrap();
        store.connect("b", "Two", None).unwrap();
        f(&store);
        drop(store);
        for entry in fs::read_dir(&dir).unwrap() {
            fs::remove_file(entry.unwrap().path()).unwrap();
        }
        fs::remove_dir(&dir).unwrap();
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
            let message = store.send_user("a", "plain").unwrap();
            let db = store.0.lock().unwrap();
            db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES('b','tool',?1,'output')",
                [serde_json::json!({"stdout":"OUT игла","stderr":"error игла","token":"do-not-search-me"}).to_string()]).unwrap();
            let body = "Локальный ОТЧЁТ".as_bytes();
            for (id, kind, bytes) in [
                ("fixture-text", "text", body),
                ("fixture-opaque", "opaque", body),
                ("fixture-invalid", "text", b"\xFF\xFE".as_slice()),
            ] {
                db.execute("INSERT INTO chat_artifacts (id,chat,name,kind,mime,size,sha256,bytes,message_id)
                    VALUES(?1,'a','fixture.dat',?2,'text/plain',?3,'fixture-digest',?4,?5)",
                    params![id,kind,bytes.len() as i64,bytes,message]).unwrap();
            }
            let tool = search(&db, SearchGroup::Tools, "ИГЛА", None, None, || false).unwrap();
            assert_eq!(tool.hits[0].chat, "b");
            assert!(
                search(
                    &db,
                    SearchGroup::Tools,
                    "do-not-search-me",
                    None,
                    None,
                    || false
                )
                .unwrap()
                .hits
                .is_empty()
            );
            assert!(
                search(&db, SearchGroup::Messages, "игла", None, None, || false)
                    .unwrap()
                    .hits
                    .is_empty()
            );
            let artifact =
                search(&db, SearchGroup::Artifacts, "отчёт", None, None, || false).unwrap();
            assert_eq!(artifact.hits.len(), 1);
            assert_eq!(artifact.hits[0].artifact.as_deref(), Some("fixture-text"));
            assert_eq!(artifact.hits[0].context[1], "ОТЧЁТ");
        });
    }
}
