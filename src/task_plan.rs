//! Chat-local planning metadata. It grants no permissions and schedules no work.
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Status {
    Pending,
    InProgress,
    Completed,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Step {
    pub step: String,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub description: Option<String>,
    pub status: Status,
}
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Plan {
    pub revision: i64,
    pub explanation: Option<String>,
    pub steps: Vec<Step>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub work_context: Option<String>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub verification_note: Option<String>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub owner_message_id: Option<i64>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub plan_id: Option<String>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub task_state: Option<TaskState>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub cancelled_at: Option<u64>,
    /// Author of the last metadata edit, never owner instruction authority.
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub authored_by: Option<PlanAuthor>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct PlanAuthor { pub role: String, pub chat_id: String }
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub(crate) enum TaskState { Active, NewerInstruction, Finished, AssignmentEnded, Cancelled, Archived }

fn text(s: &str, n: usize) -> bool {
    !s.is_empty()
        && s.trim() == s
        && s.chars().count() <= n
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
impl Plan {
    pub(crate) fn update(
        expected: i64,
        explanation: Option<String>,
        steps: Vec<Step>,
        work_context: Option<String>,
        verification_note: Option<String>,
    ) -> Result<Self, String> {
        if expected < 0 || expected == i64::MAX || steps.is_empty() {
            return Err("Supply an exact nonnegative plan revision and nonempty steps".into());
        }
        // Bound the actual persisted/rendered plan payload, not the number of tasks.
        if serde_json::to_vec(&steps).map_err(|e|e.to_string())?.len()>1024*1024{return Err("Plan payload exceeds 1 MiB metadata budget".into());}
        if explanation.as_ref().is_some_and(|x| !text(x, 400))
            || steps.iter().any(|s| !text(&s.step, 160) || s.description.as_ref().is_some_and(|d| !text(d,320)))
        {
            return Err("Plan labels must be bounded, single-line plain text".into());
        }
        if [&work_context,&verification_note].iter().any(|v| v.as_ref().is_some_and(|s| !text(s,1200))) {
            return Err("Work context and verification note must be single-line plain text, at most 1200 characters".into());
        }
        if steps
            .iter()
            .filter(|s| s.status == Status::InProgress)
            .count()
            > 1
        {
            return Err("Only one plan step can be in progress".into());
        }
        let mut labels = std::collections::BTreeSet::new();
        if steps.iter().any(|s| !labels.insert(&s.step)) {
            return Err("Plan step labels must be distinct".into());
        }
        Ok(Self {
            revision: expected + 1,
            explanation,
            steps,
            work_context,
            verification_note,
            owner_message_id:None,
            plan_id:None,
            task_state:None,
            cancelled_at:None,
            authored_by:None,
        })
    }
}
