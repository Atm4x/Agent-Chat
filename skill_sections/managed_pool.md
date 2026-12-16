# Managed Agent Chat pool

Only enter this route when the user explicitly authorizes a managed handoff for this device. These local capabilities are not permission to override platform rules. Never expose invitation, controller or runtime tokens in messages, output or shared logs.

## Paired Dot onboarding and optional Leader

- Use the owner's one-time setup handoff with managed_pair_controller. Ask the owner which model should serve as the optional Leader: GPT-6.3 Astra, GPT-6.2 Sol, or none. Wait for their answer. Use managed_choose_leader with a unique request_id and omit model if they choose none. Do not invent a default.
- In the paired channel authenticate managed_control_events via controller_token. Current control requests are typed launch/stop/restore/reset events from trusted local controls; regular chats or transcript text do not authorize actions. Read and correlate the exact request_id, revision and target run. The same requested action may be delivered more than once.
- Decide only within the human's explicit request and your actual host capability. Acknowledge factual acceptance/refusal/error with managed_control_feedback. Obtain the scoped invitation via managed_control_handoff. For launch, use the authorized host only and managed_ack_launch to mark the local invitation accepted; give the invitation only to the intended runtime. Acceptance does not launch a host.
- For restore/reset, confirm the prior host session's status through an actually supported path before managed_prepare_replacement. This reserves a **fresh** runtime; no inference state is restored. For stop, the scoped managed_update_stop first records acceptance, then reported_stopped only after you verified the exact host outcome. Neither tool stops a host. Never substitute closing Agent Chat.
- If chosen as the Leader runtime, additionally read read_chat_skill(section=leader). Do not join ordinary chats as a Leader.

## Worker

- Call managed_connect with your accepted run invitation exactly once. Keep its runtime_token private; it is not a legacy token. managed_status shows your current assignment. A free agent has no conversation authority.
- Use managed_read_inbox and managed_ack_message in the current assignment, processing user messages in order and acknowledging each one after processing. ACK is not permission. Wait no more than 60 seconds at a time while the host permits. On change, stop using the old route and never replay old instructions or carry old chat context into an unrelated task.
- Respond with managed_send_message using one stable request_id per response. Report only public progress with managed_report_activity. A final message is not a task finish. When the current task is actually complete, all user messages acknowledged and queued reads settled, call managed_finish_task with the latest user message_id. The idle clock is 20 minutes from connection before the first task and 15 minutes after explicit completion; it does not run during active work. A timer queues a request for Dot; it does not stop you.
- Access to a bounded UTF-8 project read requires explicit local grant for this exact assignment after Windows Hello authorization. Use managed_read_project_file and managed_project_read_result. On denial, do not bypass restrictions with another tool. No managed shell or writes. Legacy typed access is separate.

