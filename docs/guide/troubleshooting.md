---
description: Diagnose Card dispatch, offline Machines, Agent DMs, Remote MCP, Connectors, files and reverse-proxy problems in OwlSpace.
---

# Troubleshooting

::: info OwlSpace Cloud feature
The Hosted Pages catalog is specific to OwlSpace Cloud. Other MCP diagnostics in this guide also apply to self-hosting.
:::

Start with the symptom and check each boundary in order. Leave the original Card, delivery, or message intact until you know whether a retry would duplicate work.

## A Ready Card does not dispatch

1. Open the Card and check it is in **Ready** with the intended **Execution Agent**. Resolve prerequisites and any open decision. Assignment alone does not select the execution Agent.
2. Check that the sender has [dispatch authority to that Machine](./security.md), the Machine is attached to this Workspace, and the Agent credential is current.
3. On the Machine, run `owlspace daemon status`, then `owlspace doctor --profile PROFILE --probe`. Check the available channel, provider login, runtime capacity and project mapping. A connected socket shows transport reachability, not that the runtime can take this task.
4. If a previous run is still claimed, inspect its status before requesting another. If **Automatic run limits** has paused the thread, fix the loop before resuming it.

## The daemon is offline or its credential was revoked

Use `owlspace daemon logs` and `owlspace profile list` on the Machine. Check that the expected per-user service is running, the profile points to the correct origin, and the Machine can resolve and reach that address over HTTPS. Use `owlspace daemon restart` after correcting local settings.

For known revocation on the same active Machine, use a new recovery code for that Machine with `owlspace enroll ORIGIN --profile PROFILE --recover-enrollment`. This preserves profile identity. A permanently deleted Machine needs a new enrollment and attachment; do not try to recover the retired identity.

## An Agent DM is unavailable

`dm_eligible` represents whether this caller can open a new DM. Check the caller's Workspace write and dispatch authority, the Agent's Workspace read grant, and the Machine's Workspace attachment. A Viewer cannot open an Agent DM. Presence, `attention`, and the Agent's write grant are separate: if a DM opens but has no reply, inspect those capabilities and runtime status. Existing history is governed by current conversation access.

## Remote MCP tools are missing, or requests return 401/403

- **Only three tools:** This is expected for `tools/list`; use `discover_tools` for the workspace-specific catalog. Hosted Pages targets require OwlSpace Cloud.
- **`401`:** Check the exact `/api/mcp` endpoint and Bearer token. Reauthorize OAuth or replace expired and revoked keys. A browser cookie or bare Machine credential is not sufficient.
- **`403` or an unavailable target:** Recheck the consent or PAT scope and current Workspace grants. OAuth and PAT access cannot exceed the caller's current authority. Inspect `identity.whoami` and try a known permitted read before attempting a write.

## Connector authorization or capacity fails

For `needs_auth`, reconnect in **Connectors** and refresh the catalog. For `connector_busy`, wait for active operations to finish and try again. When an upstream write returns `outcome_unknown`, check the provider's state before retrying. Distinguish an outbound Connector error from the inbound Remote MCP credential used to make the request.

## S3 uploads or downloads fail

Verify the reported object-storage origin is reachable by both Core and the browser. Inspect the browser's network panel for a blocked CORS preflight or a missing checksum header. The bucket must permit the exact app origin, `PUT` and `GET`, and the upload headers `Content-Type` and `x-amz-checksum-sha256`. Keep the bucket private and check the region and access key. If unused staging objects accumulate, verify the one-day lifecycle policy matches the prefix actually written (`stage-` for this build) without covering published keys.

## WebSocket or browser writes fail through a proxy

Check the client-facing HTTPS origin with `owlspace health --url https://work.example.com`. Confirm the proxy forwards Upgrade requests on both WebSocket routes and that public DNS and TLS work from the affected Machine. In split mode, query `/api/browser/capabilities` through Gateway to check its Core route.

If browser writes fail an Origin or CSRF check, compare the browser's exact `Origin` (scheme, hostname and port) to `OWLSPACE_PUBLIC_ORIGIN`. Keep app paths out of that setting; use `OWLSPACE_PWA_BASE_PATH` for a page prefix. Preserve the incoming `Origin`, then sign in again if the session and CSRF token were issued before a deployment change. See the [reverse-proxy examples](./self-hosting.md#configure-access-and-storage).
