# Dot lifecycle: one authorized Worker, one chat

Agent Chat records the owner's choice, Worker invitations, and local connection receipts. Dot acts on the separate host that actually starts or stops the agent. Neither an app button nor an MCP receipt can prove that a host process started or stopped.

## Set up

1. Configure the existing local `agent_chat` connector in **App settings → Codex MCP** and reload MCP in Codex if it was already open. **Verify** checks the 44-tool catalog, not host reachability or permissions. Do not configure a second connector.
2. Open a managed chat, select the exact Worker, then open the folder menu's **Access → Dot delegation**. If Dot is not paired, send it the owner-created one-time setup handoff privately and have it call `managed_pair_controller`. Pairing is not a grant. Do not put the invitation or returned controller credential in regular chat, source, logs, or command arguments.
3. Enable lifecycle for an exact existing Worker, or reserve one free slot and pick its model without starting anything. The paired Dot can discover only its approved routes with the `list` action. Copying that nonsecret route manually is optional. The permission is revocable and lasts no longer than the existing delegation (up to one hour). The approved original Agent Chat `run_id` is the stable anchor for these methods. A replacement has a separate `run_id`: do not select by displayed model or slot label. Keep the approved chat ID and anchor in the authorized integration alongside the private host route, not in agent prompts.

## Follow one exact lifecycle

Call `managed_dot_lifecycle` on the same connector, using the authorized `controller_token`, exact `chat_id`, original `run_id` and one typed `action`. See `tools/list` for the input contract and honor the action's actual receipt. For mutations pass the exact current generation as `expected_run_id` even after it differs from the original `run_id` anchor.

| Action | Use it for | It does not prove |
|---|---|---|
| `list` | Read only the current owner-approved lifecycle routes for this paired Dot. No chat or run ID is needed. | That any host is running or available. |
| `status` | Read the currently authorized exact route and local state before acting or recovering from an uncertain response. | That an offline host stopped. |
| `launch_handoff` | Obtain the exact reserved Worker invitation if permitted. Pass it privately to that intended agent. Record the invitation ID for the subsequent launch report. | That the host started or that the agent connected. |
| `record_host_launch` | After a real launch succeeds, report the exact `host_ref` and the corresponding `invitation_id` as `request_id`. Keep the link between the actual host identity and the Agent Chat run. | A local MCP connection or a verified provider inference context. |
| `request_stop` | Create the exact typed request for the registered `host_ref`. Dot must use its supported host control, within existing authorization. | That the host stopped or that a previous effect was rolled back. |
| `confirm_host_stop` | Report `stopped`, `completed` or `absent` for the exact saved host reference and request, only when actually established. An unknown outcome is not confirmation. | That Agent Chat itself observed the external host. |
| `request_restore` | Open the exact typed Restore request under this grant. | That the previous host is absent or that a replacement is running. |
| `restore_handoff` | Obtain the exact replacement handoff only after the old host has a matching stop/completion/absence receipt. Check the newly returned `run_id` and invitation before reporting its launch. | That the old model context resumed, or that opening a new host is necessary. |

The intended Worker, not Dot, confirms a local runtime with `managed_connect`. An idle Worker can receive the typed `delegated_graceful_stop_requested` event and call `managed_disconnect`. That event does not stop the native host. The server rejects terminal host reports while the local Worker is still reporting fresh contact. If a replacement uses the same native host reference, the host must support that reactivation; the new local run still does not prove that the provider context resumed. Dot keeps a private map from each actual Agent Chat run to its exact host-side agent reference. If a host outcome is unknown, check the exact existing request and reference rather than issuing another launch, inferring absence, or matching by model. If platform approval is required, use the normal approval route. Do not submit a host confirmation for an action the host did not actually verify.

Use a distinct idempotency ID per action and retry only with identical inputs. The launch report explicitly uses the exact invitation ID. Invitation replays return only status, not another secret or permission to launch. If the prior launch outcome is unknown or its handoff was lost, reconcile the exact host; do not launch again. The status flags report local MCP observation separately from host information supplied by Dot; Agent Chat does not independently verify the host report.

## Send an instruction and check the receipt

Use `managed_dot_dispatch` for text. Dot is the visible author. A new task gets an idempotency request ID; use the same ID only to retry the same text. **Queued** means retained locally, **Delivered** means returned through the Worker's inbox, and **Read** means acknowledged. An offline exact Worker does not receive messages after revocation or expiry. Dot's instruction is not an owner signature and does not grant signed writes, shell, or broader platform access. Existing owner and platform controls remain independent.
