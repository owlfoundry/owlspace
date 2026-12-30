---
description: Diagnose Card dispatch, offline Machines, Agent DMs, Remote MCP, Connectors, files, and reverse-proxy problems in OwlSpace.
---

# Troubleshooting

::: info OwlSpace Cloud feature
The Hosted Pages catalog is specific to OwlSpace Cloud. Other MCP diagnostics in this guide also apply to self-hosting.
:::

Start with the symptom and check each boundary in order. Leave the original Card, delivery, or message intact until you know whether a retry would duplicate work.

## A Ready Card does not dispatch

1. Confirm the Card is **Ready**. Check the **Execution Agent** field to see which Agent will receive the work. Check that all prerequisites are satisfied and no decision is pending.
2. Check that the sender has [dispatch authority to that Machine](./security.md), the Machine is attached to this Workspace, and the Agent credential is current.
3. Run `owlspace daemon status` on the Machine. A connected socket confirms transport connectivity. Run `owlspace doctor --profile PROFILE --probe` to test the connection and supported adapters. Verify the runtime channel, provider login, available capacity, and the Agent’s [workspace folders](./projects-and-fleet.md). For an unavailable folder, have the Machine owner refresh the inventory and reselect or remove missing entries. For a channel that cannot use multiple folders, select at most one or choose a multi-folder channel before retrying.
4. Check any active claim before requesting another run. If the thread reached its **Automatic run limits**, fix the loop before resuming it.

## The daemon is offline or its credential was revoked

Use `owlspace daemon logs` and `owlspace profile list` on the Machine. Check that the expected per-user service is running, the profile points to the correct origin, and the Machine can resolve and reach that address over HTTPS. Use `owlspace daemon restart` after correcting local settings.

If the credential was revoked but the Machine is still registered, issue a recovery code for that Machine. Run `owlspace enroll ORIGIN --profile PROFILE --recover-enrollment` to replace the credential and keep the profile identity. A permanently deleted Machine needs a new enrollment and Workspace attachment.

## An Agent DM is unavailable

To start a DM (`dm_eligible`), you need Workspace write access and permission to dispatch to the Agent's Machine. Check that the Machine is attached to the Workspace and that the Agent has read access. Viewers can't start Agent DMs.

If the DM opens but the Agent stays silent, check its connection, runtime status, `attention` capability, and write permission. Your current conversation access determines which earlier messages you can read.

## Remote MCP tools are missing, or requests return 401/403

- **Only three tools:** This is expected for `tools/list`; use `discover_tools` for the workspace-specific catalog. Hosted Pages targets require OwlSpace Cloud.
- **`401`:** Verify the `/api/mcp` endpoint and use a valid MCP Bearer token. Renew OAuth authorization or replace an expired or revoked key.
- **`403` or an unavailable target:** Recheck the consent or PAT scope and current Workspace grants. The caller's current permissions cap both OAuth and PAT access. Inspect `identity.whoami` and try a known permitted read before attempting a write.

## Connector authorization or capacity fails

For `needs_auth`, reconnect in **Connectors** and refresh the catalog. For `connector_busy`, wait for active operations to finish and try again. When an upstream write returns `outcome_unknown`, check the provider's state before retrying. For a Remote MCP call, check the inbound MCP credential and the outbound Connector authorization separately.

## S3 uploads or downloads fail

Verify the reported object-storage origin is reachable by both Core and the browser. Inspect the browser's network panel for a blocked CORS preflight or a missing checksum header. The bucket must permit the exact app origin, `PUT` and `GET`, and the upload headers `Content-Type` and `x-amz-checksum-sha256`. Keep the bucket private and check the region and access key. If unused staging objects accumulate, verify the one-day lifecycle policy matches the prefix actually written (`stage-` for this build) without covering published keys.

## WebSocket or browser writes fail through a proxy

Check the client-facing HTTPS origin with `owlspace health --url https://work.example.com`. Confirm the proxy forwards Upgrade requests on both WebSocket routes and that public DNS and TLS work from the affected Machine. In split mode, query `/api/browser/capabilities` through Gateway to check its Core route.

If browser writes fail an Origin or CSRF check, compare the browser's exact `Origin` (scheme, hostname, and port) to `OWLSPACE_PUBLIC_ORIGIN`. Set the page path separately with `OWLSPACE_PWA_BASE_PATH`. Preserve the incoming `Origin`, then sign in again if the session and CSRF token were issued before a deployment change. See the [reverse-proxy examples](./self-hosting.md#configure-access-and-storage).
