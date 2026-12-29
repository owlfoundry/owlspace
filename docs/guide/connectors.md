---
description: Connect OwlSpace Agents to external MCP and Composio tools, manage access and catalogs, and handle uncertain tool outcomes.
---

# Connectors

A Connector lets an authorized OwlSpace caller use tools from another service. For example, connect Linear so an Agent can inspect a source issue before updating a Card. This is **outbound** from OwlSpace. Use [Remote MCP](./remote-mcp.md) when an external client needs to access OwlSpace itself.

## Add and authorize a Connector

1. Open **Connectors → Add connector** in Organization, Workspace or Personal settings. Choose the smallest scope the workflow needs.
2. For **Remote MCP**, enter the provider's Streamable HTTP URL and select no authentication (`none`), Bearer (`bearer`), custom headers (`custom_headers`), or OAuth (`oauth2`). Presets fill in provider defaults: GitHub uses Bearer, Linear and Notion use OAuth. Select **Connect** to grant OAuth access when required.
3. For **Composio**, an Organization administrator first configures the Organization's Composio API key. Choose a supported toolkit, complete the Composio linking flow, and check the connection before use. Composio is an external service; its Connector driver is part of the core integration surface.
4. Select **Refresh** after changing authorization or when the provider adds tools. Inspect the cached catalog before enabling writes.

## Choose who can use it

An Organization Connector is shared across its permitted Workspaces; a Workspace Connector is specific to one Workspace; a Personal Connector belongs to its owner. Reading a cached tool schema and invoking the tool are different permissions. Calls require current Workspace write authority. An Agent calling a Personal Connector needs an eligible, live delivery for its owner and must select it with `--delivery`. A bare Machine credential cannot call an upstream tool.

Administrators can cap registration counts by namespace. CLI and MCP catalog listings are paginated; page size is up to 50 entries. Core bounds upstream request time and payload size. Refresh a stale catalog instead of assuming every upstream tool is immediately visible.

## Discover and call from the CLI or MCP

```sh
owlspace connectors list
owlspace connectors discover "search"
owlspace connectors describe --scope workspace --connector CONNECTOR_SLUG --tool TOOL_NAME
```

For `owlspace connectors call`, pass the same scope, slug and tool flags, and pipe one JSON arguments object on stdin. Use `{}` only for a tool whose schema requires no arguments. Remote MCP equivalents include `connectors.discover_connector_tools`, `connectors.describe_connector_tool`, and `connectors.call_tool`.

## Handle an interrupted call

Reconnect on `needs_auth` and retry only after confirming the previous request did not execute. A `connector_busy` response indicates capacity is occupied; wait before reattempting. A timeout can return `outcome_unknown`: inspect the upstream system for the action before retrying. `response_too_large` with `executed: true` means the action completed but the result did not fit the response, so inspect the provider instead of reissuing the write. The proxy makes one upstream attempt per call.

Outbound OAuth and all catalog calls follow the deployment's URL and egress policy. Self-hosters can set `OWLSPACE_CONNECTOR_ALLOW_PRIVATE_HTTP=false` to require HTTPS DNS endpoints for Remote MCP Connectors; see [configuration](./configuration.md).
