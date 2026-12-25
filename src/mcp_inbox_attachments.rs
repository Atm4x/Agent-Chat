//! MCP inbox attachment presentation, never a new message or a new access grant.
#[path = "inbox_attachment_types.rs"]
mod types;

use crate::store::Store;
use rmcp::model::{CallToolResult, ContentBlock, Resource};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use types::Kind;

const MAX_REPLY_WIRE: usize = 4 * 1024 * 1024;
const MAX_EXTRA_WIRE: usize = 512 * 1024;
const MAX_BLOCK_WIRE: usize = 352 * 1024;
const MAX_BINARY_BYTES: usize = 256 * 1024;
const MAX_TEXT_BYTES: usize = 24 * 1024;
const MAX_VALIDATE_BYTES: usize = 768 * 1024;
const MAX_ATTACHMENTS: usize = 72; // typed content blocks per bounded inbox response, not a storage limit
static INLINE_WORKERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

pub(super) struct Auth {
    run: String,
    token: String,
}
impl Auth {
    pub(super) fn from_args(v: &Value) -> Option<Self> {
        Some(Self {
            run: v.get("run_id")?.as_str()?.to_owned(),
            token: v.get("runtime_token")?.as_str()?.to_owned(),
        })
    }
}
struct Entry {
    mid: i64,
    revision: Option<i64>,
    id: String,
    name: String,
    size: u64,
    sha256: String,
}
fn entries(v: &Value) -> Vec<Entry> {
    let mut list = Vec::new();
    let mut seen = BTreeSet::new();
    for message in v["messages"].as_array().into_iter().flatten() {
        let Some(mid) = message["id"].as_i64() else {
            continue;
        };
        let revision = message["revision"].as_i64();
        for a in message["artifacts"].as_array().into_iter().flatten() {
            if list.len() == MAX_ATTACHMENTS {
                return list;
            }
            let (Some(id), Some(name), Some(size), Some(sha256)) = (
                a["id"].as_str(),
                a["name"].as_str(),
                a["size"].as_u64(),
                a["sha256"].as_str(),
            ) else {
                continue;
            };
            if id.is_empty()
                || !id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ':' | '_'))
                || !seen.insert((mid, id))
            {
                continue;
            }
            list.push(Entry {
                mid,
                revision,
                id: id.into(),
                name: name.into(),
                size,
                sha256: sha256.into(),
            });
        }
    }
    list
}
fn reference(e: &Entry) -> ContentBlock {
    ContentBlock::resource_link(Resource::new(format!("agent-chat-artifact://{}",e.id),e.name.clone())
        .with_size(e.size).with_description("Scoped Agent Chat original. Use managed_read_artifact with the current assignment; never open a host path."))
}
fn wire<T: serde::Serialize>(v: &T) -> usize {
    serde_json::to_vec(v).map_or(usize::MAX, |b| b.len())
}
fn manifest(e: &Entry, kind: &str, i: Option<usize>, mime: Option<&str>) -> Value {
    let mut result = json!({"message_id":e.mid,"revision":e.revision,"artifact_id":e.id,
        "type":kind,"content_index":i});
    if let Some(mime) = mime {
        result["mime_type"] = json!(mime);
    }
    result
}
fn inline(
    kind: Kind,
    name: &str,
    bytes: Vec<u8>,
) -> Option<(&'static str, &'static str, ContentBlock)> {
    use base64::Engine;
    let mime = types::validate(kind, name, &bytes)?;
    let (kind, block) = match kind {
        Kind::Image => (
            "image",
            ContentBlock::image(
                base64::engine::general_purpose::STANDARD.encode(bytes),
                mime,
            ),
        ),
        Kind::Audio => (
            "audio",
            ContentBlock::audio(
                base64::engine::general_purpose::STANDARD.encode(bytes),
                mime,
            ),
        ),
        Kind::Text => ("text", ContentBlock::text(String::from_utf8(bytes).ok()?)),
        Kind::Resource => return None,
    };
    Some((kind, mime, block))
}
fn response(envelope: Value, extra: Vec<ContentBlock>) -> crate::store::Result<CallToolResult> {
    let mut out = CallToolResult::structured(envelope);
    out.content.extend(extra);
    if wire(&out) > MAX_REPLY_WIRE {
        let mut old = out.structured_content.take().expect("structured inbox");
        old.as_object_mut()
            .expect("inbox object")
            .remove("artifact_content");
        out = CallToolResult::structured(old);
        if wire(&out) > MAX_REPLY_WIRE {
            // A legacy oversized duplicated envelope can still use the already-supported
            // structured content without emitting a second copy into the tool text.
            out.content = vec![ContentBlock::text(
                "Read structuredContent for the exact Agent Chat inbox.",
            )];
        }
        if wire(&out) > MAX_REPLY_WIRE {
            return Err("Inbox exceeds the bounded transport size; nothing acknowledged".into());
        }
    }
    Ok(out)
}

fn pack(
    store: &Store,
    auth: &Auth,
    assignment: &str,
    mut envelope: Value,
    items: Vec<Entry>,
    inline_enabled: bool,
) -> crate::store::Result<CallToolResult> {
    let mut plan = Vec::with_capacity(items.len());
    let mut remaining = MAX_EXTRA_WIRE;
    // Reserve all fallback links before spending any budget on inline content. A full-size
    // earlier file cannot consume the references for later items in the same delivered page.
    for e in items {
        let index = plan.len() + 1; // rmcp's normal structured envelope stays at content[0]
        let block = reference(&e);
        let reference_meta = manifest(&e, "resource_link", Some(index), None);
        // Manifest is duplicated in the structured and compatibility text envelopes;
        // allow an escape expansion in that second copy.
        let reference_cost = wire(&block)
            .saturating_add(wire(&reference_meta).saturating_mul(3))
            .saturating_add(16);
        if reference_cost > remaining {
            break;
        }
        remaining -= reference_cost;
        plan.push((e, block, reference_meta, reference_cost));
    }
    let mut guarded = Vec::new();
    if inline_enabled {
        let mut validation_budget = MAX_VALIDATE_BYTES;
        for (i, (e, block, entry, reference_cost)) in plan.iter_mut().enumerate() {
            let kind = types::classify(&e.name);
            let cap = match kind {
                Kind::Image | Kind::Audio => MAX_BINARY_BYTES,
                Kind::Text => MAX_TEXT_BYTES,
                Kind::Resource => continue,
            };
            if e.size > cap as u64 || e.size > validation_budget as u64 || remaining < 64 {
                continue;
            }
            let n = e.size as usize;
            let wire_floor = if kind == Kind::Text {
                n
            } else {
                n.div_ceil(3) * 4
            };
            if wire_floor > MAX_BLOCK_WIRE || wire_floor > remaining.saturating_add(*reference_cost)
            {
                continue;
            }
            validation_budget -= n;
            let Ok(Some((meta, Some(bytes)))) = store.managed_inbox_artifact(
                &auth.run,
                &auth.token,
                assignment,
                e.mid,
                e.revision,
                &e.id,
                cap,
            ) else {
                continue;
            };
            if meta.sha256 != e.sha256 || meta.name != e.name || meta.size as u64 != e.size {
                continue;
            }
            let Some((tag, mime, content)) = inline(kind, &meta.name, bytes) else {
                continue;
            };
            let m = manifest(e, tag, Some(i + 1), Some(mime));
            let size = wire(&content);
            let cost = size
                .saturating_add(wire(&m).saturating_mul(3))
                .saturating_add(16);
            let delta = cost.saturating_sub(*reference_cost);
            if size > MAX_BLOCK_WIRE || delta > remaining {
                continue;
            }
            remaining -= delta;
            *block = content;
            *entry = m;
            guarded.push((e.mid, e.revision));
        }
    }
    if !guarded.is_empty()
        && !store
            .managed_inbox_artifacts_current(&auth.run, &auth.token, assignment, &guarded)
            .unwrap_or(false)
    {
        // A concurrent ACK/steering/reroute must never produce stale raw content.
        for (i, (e, block, entry, _)) in plan.iter_mut().enumerate() {
            *block = reference(e);
            *entry = manifest(e, "resource_link", Some(i + 1), None);
        }
    }
    if plan.is_empty() {
        return response(envelope, Vec::new());
    }
    let mut extra = Vec::with_capacity(plan.len());
    let mut content = Vec::with_capacity(plan.len());
    for (_, block, entry, _) in plan {
        extra.push(block);
        content.push(entry);
    }
    envelope["artifact_content"] = Value::Array(content);
    response(envelope, extra)
}

pub(super) async fn respond(
    store: &Store,
    auth: Option<Auth>,
    envelope: Value,
) -> crate::store::Result<CallToolResult> {
    let items = entries(&envelope);
    let Some((auth, assignment)) = auth
        .zip(envelope["assignment_id"].as_str().map(str::to_owned))
        .filter(|_| !items.is_empty())
    else {
        return response(envelope, Vec::new());
    };
    match INLINE_WORKERS.try_acquire() {
        Ok(permit) => {
            let store = store.clone();
            tokio::task::spawn_blocking(move || {
                let _permit = permit;
                pack(&store, &auth, &assignment, envelope, items, true)
            })
            .await
            .map_err(|_| "Inbox attachment worker stopped; nothing acknowledged")?
        }
        // References come from the already authorized inbox, and do not load bytes.
        Err(_) => pack(store, &auth, &assignment, envelope, items, false),
    }
}

/// Preserve the original operation result/error. Successful assigned tools
/// and errors that already observed steering can carry an exact inbox page.
pub(super) async fn attach_steering(
    store:&Store,auth:Auth,assignment:&str,exclude_message:Option<i64>,result:&mut CallToolResult,
){
    let Some(data)=result.structured_content.as_mut() else{return;};
    if !data.is_object()||data["next_action"]=="stop_local_wait"||data["server_event"]["kind"]=="app_closing"{return;}
    if data["steering"].is_null() && result.is_error!=Some(true)
        && let Ok(Some(notice))=store.coding_steering_excluding(&auth.run,&auth.token,assignment,exclude_message) {
        data["steering"]=notice;
    }
    // Reserve room for both structured+text envelopes and the soft attachment
    // budget before marking any sidecar item delivered.
    if data["steering"]["pending_message_id"].as_i64().is_none()
        || wire(result)>MAX_REPLY_WIRE-2*1024*1024 {return;}
    let Ok(items)=store.managed_inbox_bounded(&auth.run,&auth.token,assignment,Some(96*1024),exclude_message) else{return;};
    if items.is_empty(){return;}
    let page=json!({"assignment_id":assignment,"messages":items});
    let Ok(packed)=respond(store,Some(auth),page).await else{return;};
    let Some(mut page)=packed.structured_content else{return;};
    let offset=result.content.len();
    if let Some(entries)=page.get_mut("artifact_content").and_then(Value::as_array_mut){
        for entry in entries {
            if let Some(i)=entry["content_index"].as_u64(){entry["content_index"]=json!(i+offset as u64);}
        }
    }
    let mut extended=result.clone();
    let data=extended.structured_content.as_mut().expect("steering is structured");
    data["steering"]["next_action"]=json!("Process the delivered steering_inbox; check signature and report the exact verdict before further changes. Do not retry stale work.");
    data["steering_inbox"]=page;
    if data.get("operation_id").is_some() && data.get("next_action").is_some(){
        data["next_action"]=json!("steering");
    }
    // Include a textual control envelope for MCP clients that expose content
    // only. Binary blocks follow in the exact manifest order.
    extended.content.push(ContentBlock::text(json!({"steering_inbox":data["steering_inbox"]}).to_string()));
    extended.content.extend(packed.content.into_iter().skip(1));
    if wire(&extended)<=MAX_REPLY_WIRE{*result=extended;}
}
