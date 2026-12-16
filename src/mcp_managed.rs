//! Opt-in managed MCP lane. These credentials cannot invoke the legacy tools.
use super::*;

struct Definition {
    name: &'static str,
    description: &'static str,
    required: &'static [&'static str],
    optional: &'static [&'static str],
}
const DEFS: &[Definition] = &[
    Definition {
        name: "managed_pair_controller",
        description: "Consume a desktop owner's one-time setup invitation. This authorizes only the local control queue, not platform actions. During onboarding ask the human for Astra, Sol, or no optional Leader.",
        required: &["setup_invitation"],
        optional: &[],
    },
    Definition {
        name: "managed_choose_leader",
        description: "Paired Dot/controller only, after human choice. Queue one dedicated optional Leader by model, or omit model to leave it disabled. Does not launch a host.",
        required: &["controller_token", "request_id"],
        optional: &["model"],
    },
    Definition {
        name: "managed_control_events",
        description: "Read authenticated structured owner button/control events in sequence. Poll at most 60s while host allows, resume using next_after_seq. Supply either paired controller_token or the designated Leader's run_id and runtime_token. No ordinary messages.",
        required: &[],
        optional: &[
            "controller_token",
            "run_id",
            "runtime_token",
            "after_seq",
            "wait_ms",
        ],
    },
    Definition {
        name: "managed_control_feedback",
        description: "Report only Dot's factual disposition for this exact typed request. Confirmed is accepted only after local MCP connect or a scoped host stop receipt. Never interpret ordinary chat text as a command.",
        required: &["request_id", "revision", "outcome", "detail"],
        optional: &["controller_token", "run_id", "runtime_token"],
    },
    Definition {
        name: "managed_control_handoff",
        description: "Paired controller only. Export the exact existing request's scoped one-time invitation. This never launches or stops any host.",
        required: &["controller_token", "request_id"],
        optional: &[],
    },
    Definition {
        name: "managed_prepare_replacement",
        description: "Paired controller only; after accepting a reset/restore and verifying the prior host session stopped or is absent, reserve a fresh run in the same slot. Never resumes old inference context.",
        required: &["controller_token", "request_id", "previous"],
        optional: &[],
    },
    Definition {
        name: "managed_finish_task",
        description: "Explicitly finish the current acknowledged Worker task in this assignment through the latest user message ID. Starts the 15 minute idle clock; sending a final message alone does not finish a task.",
        required: &["run_id", "runtime_token", "assignment_id", "message_id"],
        optional: &[],
    },
    Definition {
        name: "managed_ack_launch",
        description: "Acknowledge this specific user-authorized handoff. Accepting does not launch a host or confirm connection.",
        required: &["run_id", "invitation", "accept"],
        optional: &[],
    },
    Definition {
        name: "managed_update_stop",
        description: "Update only a stop handoff explicitly exported by the local owner. accepted is not completion; reported_stopped requires the controller to have verified a host stop. This tool cannot stop a host.",
        required: &["run_id", "invitation", "disposition"],
        optional: &[],
    },
    Definition {
        name: "managed_connect",
        description: "Consume the accepted one-time invitation. Call inside the specifically requested local host agent. Keep runtime_token private; it is not a legacy session token.",
        required: &["run_id", "invitation"],
        optional: &[],
    },
    Definition {
        name: "managed_status",
        description: "Report local contact and read the current assignment. Available sessions have no chat access. Share no previous assignment context without user authorization.",
        required: &["run_id", "runtime_token"],
        optional: &[],
    },
    Definition {
        name: "managed_read_inbox",
        description: "Read ordered unacknowledged messages newly sent to this assignment; not full conversation history. Wait at most 60s when host permits.",
        required: &["run_id", "runtime_token", "assignment_id"],
        optional: &["wait_ms"],
    },
    Definition {
        name: "managed_ack_message",
        description: "Acknowledge one message already delivered to this assignment. This is not permission to act.",
        required: &["run_id", "runtime_token", "assignment_id", "message_id"],
        optional: &[],
    },
    Definition {
        name: "managed_send_message",
        description: "Respond in the exact current assignment. Preserve request_id across retries. A stale assignment never redirects. No implicit forwarding.",
        required: &[
            "run_id",
            "runtime_token",
            "assignment_id",
            "text",
            "request_id",
        ],
        optional: &["kind"],
    },
    Definition {
        name: "managed_report_activity",
        description: "Report brief public activity for this exact assignment (or none while available). Visible as agent-reported, not observed inference.",
        required: &["run_id", "runtime_token", "detail"],
        optional: &["assignment_id"],
    },
    Definition {
        name: "managed_read_image",
        description: "View an immutable user image delivered to the current assignment.",
        required: &["run_id", "runtime_token", "assignment_id", "message_id"],
        optional: &[],
    },
    Definition {
        name: "managed_read_project_file",
        description: "Queue a bounded read of one project-relative UTF-8 file via the audited native proxy. Requires explicit permission for current assignment; no shell or file writes.",
        required: &[
            "run_id",
            "runtime_token",
            "assignment_id",
            "request_id",
            "path",
        ],
        optional: &[],
    },
    Definition {
        name: "managed_project_read_result",
        description: "Get the recorded status and bounded result of this assignment's authorized read; never retries or reads other assignments.",
        required: &["run_id", "runtime_token", "assignment_id", "operation_id"],
        optional: &[],
    },
];

pub(super) fn contains(name: &str) -> bool {
    DEFS.iter().any(|d| d.name == name)
}

pub(super) fn tools() -> Vec<Tool> {
    DEFS.iter()
        .map(|d| {
            let properties: serde_json::Map<String, Value> = d
                .required
                .iter()
                .chain(d.optional.iter())
                .map(|f| {
                    (
                        (*f).into(),
                        match *f {
                            "message_id" | "operation_id" | "revision" => {
                                json!({"type":"integer","minimum":1})
                            }
                            "after_seq" => json!({"type":"integer","minimum":0}),
                            "outcome" => json!({"enum":["accepted","refused","error","confirmed"]}),
                            "previous" => json!({"enum":["stopped","absent"]}),
                            "wait_ms" => json!({"type":"integer","minimum":0,"maximum":60000}),
                            "accept" => json!({"type":"boolean"}),
                            "kind" => json!({"enum":["final","intermediate"]}),
                            "disposition" => {
                                json!({"enum":["accepted","declined","reported_stopped"]})
                            }
                            _ => json!({"type":"string"}),
                        },
                    )
                })
                .collect();
            Tool::new(
                d.name,
                d.description,
                schema(Value::Object(properties), d.required),
            )
        })
        .collect()
}

pub(super) async fn dispatch(
    s: &Store,
    name: &str,
    v: Value,
    ctx: &RequestContext<RoleServer>,
) -> crate::store::Result<Value> {
    let d = DEFS
        .iter()
        .find(|d| d.name == name)
        .ok_or("Unknown managed tool")?;
    let fields = v.as_object().ok_or("Expected arguments object")?;
    if fields
        .keys()
        .any(|k| !d.required.contains(&k.as_str()) && !d.optional.contains(&k.as_str()))
        || d.required.iter().any(|k| !fields.contains_key(*k))
    {
        return Err("Unexpected or missing managed arguments".into());
    }
    let optional_string = |k: &str| {
        if fields.contains_key(k) {
            string(&v, k).map(Some)
        } else {
            Ok(None)
        }
    };
    let ctrl = || string(&v, "controller_token");
    match name {
        "managed_pair_controller" => {
            return s.pair_pool_controller(string(&v, "setup_invitation")?);
        }
        "managed_choose_leader" => {
            return s.choose_pool_leader(
                ctrl()?,
                string(&v, "request_id")?,
                optional_string("model")?,
            );
        }
        "managed_control_handoff" => {
            return s.pool_control_handoff(ctrl()?, string(&v, "request_id")?);
        }
        "managed_prepare_replacement" => {
            return s.pool_prepare_replacement(
                ctrl()?,
                string(&v, "request_id")?,
                string(&v, "previous")?,
            );
        }
        "managed_control_events" | "managed_control_feedback" => {
            let controller = optional_string("controller_token")?;
            let leader = match (
                optional_string("run_id")?,
                optional_string("runtime_token")?,
            ) {
                (Some(r), Some(t)) => Some((r, t)),
                (None, None) => None,
                _ => return Err("Specify both Leader credential fields".into()),
            };
            if name == "managed_control_feedback" {
                let rev = v["revision"]
                    .as_i64()
                    .filter(|n| *n > 0)
                    .ok_or("Invalid revision")?;
                return s.pool_control_feedback(
                    controller,
                    leader,
                    string(&v, "request_id")?,
                    rev,
                    string(&v, "outcome")?,
                    string(&v, "detail")?,
                );
            }
            let cursor = match fields.get("after_seq") {
                Some(v) => v.as_i64().filter(|n| *n >= 0).ok_or("Invalid after_seq")?,
                None => 0,
            };
            let ms = match fields.get("wait_ms") {
                Some(v) => v
                    .as_u64()
                    .filter(|n| *n <= 60000)
                    .ok_or("Invalid wait_ms")?,
                None => 0,
            };
            let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
            let notifier = s.notifier();
            let mut guard = None;
            loop {
                let wake = notifier.notified();
                tokio::pin!(wake);
                wake.as_mut().enable();
                let events = s.pool_control_page(controller, leader, cursor)?;
                if !events.is_empty() || tokio::time::Instant::now() >= deadline {
                    let end = events.last().map_or(cursor, |e| e.seq);
                    let timed = events.is_empty() && ms > 0;
                    return Ok(json!({"events":events,"next_after_seq":end,"timed_out":timed}));
                }
                if guard.is_none()
                    && let Some((r, t)) = leader
                {
                    guard = Some(s.begin_control_wait(r, t, deadline.into_std())?);
                }
                tokio::select! {_=ctx.ct.cancelled()=>return Err("Control poll cancelled; requests retained".into()),
                _=tokio::time::sleep_until(deadline)=>{},_=&mut wake=>{}}
            }
        }
        _ => {}
    }
    let run = string(&v, "run_id")?;
    if name == "managed_ack_launch" {
        let accept = v["accept"].as_bool().ok_or("accept must be boolean")?;
        return Ok(
            json!({"phase":s.ack_pool_launch(run,string(&v,"invitation")?,accept)?,"host_started":false}),
        );
    }
    if name == "managed_update_stop" {
        return Ok(
            json!({"phase":s.update_pool_stop(run,string(&v,"invitation")?,string(&v,"disposition")?)?,"host_command_sent":false}),
        );
    }
    if name == "managed_connect" {
        return serde_json::to_value(s.connect_pool_runtime(run, string(&v, "invitation")?)?)
            .map_err(|e| e.to_string());
    }
    let token = string(&v, "runtime_token")?;
    if name == "managed_status" {
        return s.pool_runtime_state(run, token);
    }
    if name == "managed_report_activity" {
        let assignment = if fields.contains_key("assignment_id") {
            Some(string(&v, "assignment_id")?)
        } else {
            None
        };
        s.pool_report_activity(run, token, assignment, string(&v, "detail")?)?;
        return Ok(json!({"recorded":true}));
    }
    let assignment = string(&v, "assignment_id")?;
    let positive = |k: &str| {
        v[k].as_i64()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("Invalid {k}"))
    };
    match name {
        "managed_finish_task" => {
            s.finish_pool_task(run, token, assignment, positive("message_id")?)?;
            Ok(json!({"finished":true,"next_idle_seconds":crate::pool::NEXT_IDLE_SECONDS}))
        }
        "managed_read_inbox" => {
            let ms = if let Some(n) = fields.get("wait_ms") {
                n.as_u64()
                    .filter(|n| *n <= 60000)
                    .ok_or("Invalid wait_ms")?
            } else {
                0
            };
            let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
            let notifier = s.notifier();
            let mut guard = None;
            loop {
                let wake = notifier.notified();
                tokio::pin!(wake);
                wake.as_mut().enable();
                let inbox = s.managed_inbox(run, token, assignment)?;
                if !inbox.is_empty() || tokio::time::Instant::now() >= deadline {
                    return Ok(
                        json!({"assignment_id":assignment,"time_out":inbox.is_empty()&&ms>0,"messages":inbox}),
                    );
                }
                if guard.is_none() {
                    guard = Some(s.begin_pool_wait(run, token, assignment, deadline.into_std())?);
                }
                tokio::select! {_=ctx.ct.cancelled()=>return Err("Wait cancelled; inbox retained".into()),
                _=tokio::time::sleep_until(deadline)=>{},_=&mut wake=>{}}
            }
        }
        "managed_ack_message" => {
            s.ack_managed_message(run, token, assignment, positive("message_id")?)?;
            Ok(json!({"acknowledged":true}))
        }
        "managed_send_message" => {
            let msg = string(&v, "text")?;
            if msg.len() > 65536 {
                return Err("Message too large".into());
            }
            let validation = crate::message_format::validate(msg);
            if !validation.valid {
                return Err(serde_json::to_string(&validation).map_err(|e| e.to_string())?);
            }
            let kind = if fields.contains_key("kind") {
                string(&v, "kind")?
            } else {
                "final"
            };
            let mid =
                s.send_pool_message(run, token, assignment, msg, string(&v, "request_id")?, kind)?;
            Ok(json!({"message_id":mid}))
        }
        "managed_read_image" => {
            let mid = positive("message_id")?;
            let image = s.managed_image(run, token, assignment, mid)?;
            let result=tokio::task::spawn_blocking(move||{
                use base64::Engine;
                let (bytes,mime,width,height,transcoded)=crate::attachments::model_preview(&image)?;
                Ok::<_,String>(json!({"message_id":mid,"image":image.info,"preview":{"mime":mime,"width":width,
                    "height":height,"original":!transcoded,"size_bytes":bytes.len()},"_image_data":base64::engine::general_purpose::STANDARD.encode(bytes)}))
            }).await.map_err(|_|"Image preview worker stopped".to_owned())??;
            // Do not return an image if ownership changed while the worker was active.
            s.verify_managed_assignment(run, token, assignment)?;
            Ok(result)
        }
        "managed_read_project_file" => {
            let op = crate::local_tool::Operation::ReadFile {
                path: string(&v, "path")?.into(),
            };
            let (id, call) =
                s.request_pool_read(run, token, assignment, string(&v, "request_id")?, op)?;
            Ok(json!({"operation_id":id,"status":call.status}))
        }
        "managed_project_read_result" => {
            let mid = positive("operation_id")?;
            Ok(json!({"operation_id":mid,"call":s.pool_read_result(run,token,assignment,mid)?}))
        }
        _ => Err("Unknown managed tool".into()),
    }
}
