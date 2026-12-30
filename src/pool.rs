//! Public, token-free projections for the managed agent pool.
use serde::{Deserialize, Serialize};

/// Application ledger capacity, not a platform or model concurrency limit.
pub const SLOT_COUNT: i64 = 33;
pub const INITIAL_VISIBLE_SLOTS: usize = 6;
#[cfg(test)]
pub const WORKERS_WITH_ORCHESTRATOR: usize = SLOT_COUNT as usize - 1;
pub const ORCHESTRATOR_NEEDS_OPEN_SLOT: &str =
    "Free one worker slot before enabling the orchestrator.";
pub const ORCHESTRATOR_LEADER_OCCUPIED: &str =
    "Cancel or end the Leader session before disabling the orchestrator.";
pub const INVITATION_SECONDS: i64 = 15 * 60;
pub const SESSION_SECONDS: i64 = 24 * 60 * 60;
pub const HEARTBEAT_SECONDS: i64 = 90;
/// Observation of the local MCP lease/contact, never proof of host inference.
pub(crate) fn transport_observation(phase:&str,last_seen:Option<i64>,lease:Option<i64>,now:i64)->&'static str {
    match phase {
        "connected" if lease.is_none_or(|t|t<=now)=>"lease_expired",
        "connected" if last_seen.is_none_or(|t|now.saturating_sub(t)>HEARTBEAT_SECONDS)=>"contact_stale",
        "connected"=>"recent_contact",
        "pending"|"accepted"=>"starting",
        "reconcile"=>"reconciliation_required",
        _=>"disconnected",
    }
}


pub const MODELS: &[(&str, &str)] = &[
    ("gpt-6.3-astra", "GPT-6.3 Astra"),
    ("gpt-6.2-sol", "GPT-6.2 Sol"),
];
pub const WORKER: &str = "worker";
pub const LEADER: &str = "leader";
pub const FIRST_IDLE_SECONDS: i64 = 20 * 60;
pub const NEXT_IDLE_SECONDS: i64 = 15 * 60;
pub const IDLE_DISCONNECT_GRACE_SECONDS: i64 = 90;

pub fn model_label(id: &str) -> &str {
    MODELS.iter().find(|m| m.0 == id).map_or(id, |m| m.1)
}
pub fn role_label(id: &str) -> &str {
    if id == LEADER { "Leader" } else { "Worker" }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RecoveryRequest {
    pub id:String,
    pub slot:i64,
    pub agent_ref:String,
    pub agent_name:Option<String>,
    pub model:String,
    pub chat_title:Option<String>,
    pub expires_at:i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub recovery_requests: Vec<RecoveryRequest>,
    pub slots: Vec<Slot>,
    pub recent: Vec<Event>,
    pub device: DeviceView,
    pub control: Vec<ControlEvent>,
    pub controller_paired: bool,
    pub leader_chat_id: Option<String>,
    pub orchestrator_preference: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceView {
    pub enrolled: bool,
    pub authorization_expired: bool,
    pub fixture: bool,
    pub lease_expires_at: Option<i64>,
    pub lease_expires_local: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Slot {
    pub slot: i64,
    pub run_id: String,
    pub model: String,
    pub role: String,
    pub phase: String,
    pub requested_chat: Option<String>,
    pub chat_id: Option<String>,
    pub chat_title: Option<String>,
    pub assignment_id: Option<String>,
    pub connected_at: Option<i64>,
    pub lease_expires_at: Option<i64>,
    pub duration_minutes: i64,
    pub last_seen: Option<i64>,
    pub listening: bool,
    pub stale: bool,
    pub active_reads: i64,
    pub active_tool: Option<String>,
    pub transport_observation: String,
    pub logical_turn_state: Option<String>,
    /// Running local managed receipts, not an assertion about model activity.
    pub managed_operations_running: i64,
    pub inbox_receipt: Option<String>,
    pub activity: Option<String>,
    pub access_root: Option<String>,
    pub stop_phase: Option<String>,
    pub worker_state: Option<String>,
    pub idle_deadline: Option<i64>,
    pub pending_owner_work: bool,
    pub worker_connect_blocker: Option<String>,
    pub replacement_in_progress: bool,
    pub replacement_request_id:Option<String>,
    pub replacement_state:Option<String>,
    pub replacement_revision:Option<i64>,
    pub replacement_reserved:bool,
    pub replacement_code_expiry:Option<i64>,
    pub replacement_code_expired:bool,
    pub last_completed_assignment:Option<String>,
}

#[derive(Debug)]
pub(crate) enum OwnerSessionChangeHandoff {
    Decision(serde_json::Value),
    ConnectReserved(serde_json::Value),
}

impl Slot {
    pub fn status(&self) -> &'static str {
        match self.replacement_state.as_deref() {
            Some("pending")=>return "Session change requested",
            Some("accepted") if self.replacement_reserved=>return "Waiting for replacement connection",
            Some("accepted")=>return "Session change accepted",
            Some("cancelled") if self.replacement_reserved=>return "Change cancelled; verify host",
            // Terminal attempts are audit history, not the current runtime's
            // health. Keep the unresolved reserved replacement warning above.
            _=>{},
        }
        if self.stop_phase.as_deref() == Some("pending") {
            return "Stop requested";
        }
        if self.stop_phase.as_deref() == Some("accepted") {
            return "Stop accepted · awaiting host";
        }
        match self.phase.as_str() {
            "pending" => "Launch pending",
            "accepted" => "Accepted · not connected",
            "reconcile" => "Offline",
            "connected" if self.stale => "Offline",
            "connected" if self.managed_operations_running>0 || self.active_tool.is_some()
                || self.active_reads > 0
                || (self.role == WORKER && self.worker_state.as_deref() == Some("working")) => "Working",
            "connected" if self.inbox_receipt.as_deref() == Some("unread") => "Waiting to be read",
            "connected" if self.inbox_receipt.as_deref() == Some("queued") => "Queued",
            "connected" if self.listening && self.chat_id.is_some() => "Listening",
            "connected" if self.logical_turn_state.as_deref()==Some("active") => "Work turn open",
            "connected" if self.logical_turn_state.as_deref()==Some("waiting") => "Work turn waiting",
            "connected" if self.activity.is_some() => "Agent activity reported",
            "connected" if self.role == LEADER => "Connected",
            "connected" if self.chat_id.is_none() && self.listening => "Available · listening",
            "connected" if self.chat_id.is_none() => "Available",
            "connected" => "Idle",
            _ => "Unavailable",
        }
    }
    pub fn working_detail(&self) -> Option<&str> {
        (matches!(self.status(),"Working"|"Work turn open"|"Agent activity reported")).then(|| self.active_tool.as_deref().or(self.activity.as_deref())).flatten()
    }
    pub fn polling_while_working(&self) -> bool {
        self.status() == "Working" && self.listening
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Event {
    pub at: i64,
    pub run_id: String,
    pub slot: i64,
    pub model: String,
    pub role: String,
    pub assignment_id: Option<String>,
    pub chat_id: Option<String>,
    pub event: String,
    pub source: String,
    pub detail: String,
}

#[cfg_attr(test, derive(Deserialize))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Assignment {
    pub id: String,
    pub chat_id: String,
    pub after_id: i64,
}

#[cfg_attr(test, derive(Deserialize))]
#[derive(Debug, Serialize)]
pub struct Credentials {
    pub run_id: String,
    pub role: String,
    pub slot: i64,
    pub runtime_token: String,
    pub lease_expires_at: i64,
    pub assignment: Option<Assignment>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    pub run_id: String,
    pub assignment_id: String,
    pub model: String,
    pub role: String,
    pub source: String,
}

#[derive(Debug, Serialize)]
pub struct InboxEntry {
    #[serde(skip_serializing_if="Option::is_none")]
    pub chat_title_suggestion: Option<&'static str>,
    pub kind: String,
    pub sender: &'static str,
    pub owner_receipt_available: bool,
    /// Current reservation scope from the authenticated route, never from the proof.
    #[serde(skip_serializing_if="Option::is_none")]
    pub owner_reservation_scope: Option<serde_json::Value>,
    /// Signature-at-send metadata only; never a verifier verdict or permission.
    pub signature_present: Option<bool>,
    pub id: i64,
    pub revision: Option<i64>,
    pub text: String,
    pub attachments: Vec<String>,
    #[serde(skip_serializing_if="Vec::is_empty")]
    pub artifacts: Vec<crate::store::ChatArtifact>,
    pub image: Option<crate::attachments::ImageInfo>,
    pub(crate) question_answer: Option<crate::store::QuestionAnswer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceChallenge {
    pub device_id: String,
    pub instance_id: String,
    pub fingerprint: String,
    pub message_public_key: String,
    pub challenge_nonce: String,
    pub expires_at: i64,
    pub lease_expires_at: i64,
}

impl DeviceChallenge {
    pub fn challenge(&self) -> crate::store::Result<String> {
        let mut bytes = b"agent-chat/pool/device-message-authorization/v2\0".to_vec();
        bytes.extend(serde_json::to_vec(self).map_err(|e| e.to_string())?);
        Ok(crate::approval::b64(&crate::approval::hash(&bytes)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ControlEvent {
    pub seq: i64,
    pub revision: i64,
    pub is_current: bool,
    pub id: String,
    pub kind: String,
    pub run_id: String,
    pub replacement_run_id: Option<String>,
    pub requested_model: String,
    pub role: String,
    pub chat_id: Option<String>,
    pub state: String,
    pub source: String,
    pub detail: String,
    pub at: i64,
}
