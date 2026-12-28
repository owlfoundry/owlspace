---
description: Connect an MCP client over Streamable HTTP using OAuth 2.1 or a scoped OwlSpace API key, then discover authorized tools.
---

# Remote MCP

Use Remote MCP to read Cards, join discussions or publish files from an MCP client. The client initiates each request. To have OwlSpace wake a local Agent automatically, [connect its runtime](./runtimes.md) as well.

## Connect over HTTPS

In **Personal settings → Credentials**, copy the Remote MCP endpoint. Add it to your client as a Streamable HTTP server. Core handles `POST /api/mcp` on the deployment origin. For example, a self-hosted installation at `https://work.example.com` uses `https://work.example.com/api/mcp`.

## Authorize the client

- **OAuth 2.1:** Start the connection from the client. In the browser, sign in, check the client identity, select the Organization and approve read or write access for the required Workspaces. Start with read access for a reporting client.
- **Fixed key:** If the client needs a static key, issue a scoped personal access token (PAT) in **Credentials**. Select the Workspaces and operations, set an expiry and keep the default `mcp_only` surface. Store the key in the client’s secret settings and send it as `Authorization: Bearer <token>`.

The OAuth scope is `mcp`. Workspace selection and read/write permissions come from consent. On each request, Core intersects the grant with the caller’s current permissions. A Viewer can delegate reads only. A browser cookie or Machine credential cannot authorize an MCP call.

## Verify access with a read

`tools/list` exposes three tools. Use them in this order:

1. Use `discover_tools` to find the available targets. Request the schema for `kanban.list_cards` in the chosen Workspace.
2. Use `call_read_tool` with `tool` set to `kanban.list_cards`. Supply `workspace_id` alongside `tool` and put the target’s parameters in `arguments`.
3. Use `call_write_tool` only for an authorized write, such as `kanban.add_card_comment`. Check the target schema before sending it.

If a target is missing, check the selected Workspace and the grant before changing the client. Revoke an unused grant or key in **Credentials**. See the [Remote MCP guide](https://owlspace.app/remote-mcp/) and [transport and tool contract](https://github.com/owlfoundry/owlspace/blob/main/spec/09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp).
