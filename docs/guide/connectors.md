---
description: Connect OwlSpace Agents to external MCP and Composio tools, manage access and catalogs, and handle uncertain tool outcomes.
---

# Connectors

Use a Connector to call an external service from OwlSpace. For example, an Agent can check the original Linear issue before updating a Card. To give an external client access to OwlSpace, use [Remote MCP](./remote-mcp.md).

## Add and authorize a Connector

1. Open **Connectors → Add connector** in Organization, Workspace, or Personal settings. Choose the smallest scope the workflow needs.
2. For **Remote MCP**, enter the provider's Streamable HTTP URL and select no authentication (`none`), Bearer (`bearer`), custom headers (`custom_headers`), or OAuth (`oauth2`). Presets fill in provider defaults: GitHub uses Bearer; Linear and Notion use OAuth. Select **Connect** to grant OAuth access when required.
3. For **Composio**, an Organization administrator first configures the Organization's Composio API key. Choose a supported toolkit, complete the Composio linking flow, and check the connection before use. OwlSpace Core provides the driver for this external service.
4. Select **Refresh** after changing authorization or when the provider adds tools. Check the cached catalog for the tool and its argument schema.

## Choose who can use it

An Organization Connector is shared across its permitted Workspaces; a Workspace Connector is specific to one Workspace; a Personal Connector belongs to its owner. All five `connectors.*` proxy tools require current Workspace Write authority. This applies to catalog reads as well as tool calls. An Agent calling a Personal Connector needs an eligible, live delivery for its owner and must select it with `--delivery`. A bare Machine credential cannot call an upstream tool.

Administrators can cap registration counts by namespace. CLI and MCP catalog listings are paginated; page size is up to 50 entries. Core bounds upstream request time and payload size. Refresh the catalog to pick up new upstream tools.

## Discover and call from the CLI or MCP

```sh
owlspace connectors list
owlspace connectors discover "search"
owlspace connectors describe --scope workspace --connector CONNECTOR_SLUG --tool TOOL_NAME
```

Use the schema from `describe` to build a single JSON arguments object. For example, if the tool accepts a `query` string:

```sh
printf '%s\n' '{"query":"launch checklist"}' | \
  owlspace --profile PROFILE --workspace WORKSPACE_ID connectors call \
    --scope workspace --connector CONNECTOR_SLUG --tool TOOL_NAME
```

Replace the placeholders with values from your setup. The pipe makes the command non-interactive: pass `--profile` and `--workspace` explicitly even if a default profile is set. Use a stored `all`-surface PAT, or select the Agent credential with `--agent AGENT_ID` before `connectors call`. For an Agent using a Personal Connector, use `--scope personal` and add `--delivery DELIVERY_ID` to the call. `--scope workspace` selects the Connector namespace; `--workspace WORKSPACE_ID` selects the Workspace that authorizes the request.

In Remote MCP, use `call_read_tool` for `connectors.list_connectors`, `connectors.list_connector_tools`, `connectors.discover_connector_tools`, and `connectors.describe_connector_tool`. Use `call_write_tool` for `connectors.call_tool`, even if the upstream tool only reads data.

## Handle an interrupted call

The proxy makes one upstream attempt per call. Check the result before retrying:

- `needs_auth`: Reconnect and confirm the previous request did not execute before retrying.
- `connector_busy`: Wait for an active operation to finish, then try again.
- `outcome_unknown`: A timeout may leave the outcome unclear. Check the upstream service before retrying.
- `response_too_large` with `executed: true`: The operation completed and its result exceeded the response limit. Check the result with the provider. Repeating the write could duplicate it.

Outbound OAuth and all catalog calls follow the deployment's URL and egress policy. Self-hosters can set `OWLSPACE_CONNECTOR_ALLOW_PRIVATE_HTTP=false` to require HTTPS DNS endpoints for Remote MCP Connectors; see [configuration](./configuration.md).
