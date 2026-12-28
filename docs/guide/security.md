---
next: false
description: Understand the OwlSpace execution boundary, Machine dispatch grants, Agent permissions, personal access tokens, telemetry and component licenses.
---

# Security and licensing

Before connecting a Machine, decide who may send it work and what the Agent may do with Workspace data. Review the local account separately: a runtime can use tools and files available to that account.

## Where an Agent runs

With Bring Your Own Agent, the runtime owns execution, model credentials, tools and local approval rules. For a local Agent these stay on the Machine. OwlSpace coordinates work and records what the Agent shares, such as Card updates, comments and published files. The server provides no sandbox for the runtime.

Use a local account and project directory appropriate for the work. Review unattended tool permissions before enabling automatic dispatch. Keep secrets out of Cards, Channels and shared files.

## Two independent permission checks

1. **Who can dispatch to the Machine?** The sender needs dispatch authority and a Workspace Group with a scheduling grant to that Machine. The grant covers its Agents in that Workspace.
2. **What can the Agent read or change?** Core checks the acting principal’s current grants for the requested operation. A human-owned Agent is also limited by its owner’s permissions.

For example, a team can be allowed to dispatch research to a Machine while its Agent lacks permission to publish a file. Check the Agent’s file access before broadening the Machine’s dispatch group.

## Credentials and privacy

Use a separate [Remote MCP](./remote-mcp.md) grant for each client. Limit it to the required Workspaces and actions, then revoke it when the integration is retired. Keep enrollment and connection codes private.

Open-source builds include no analytics SDKs and send zero telemetry. The CLI’s update check fetches release artifacts without sending deployment, profile, credential or usage data. Report security issues through the [private reporting process](https://github.com/owlfoundry/owlspace/blob/main/SECURITY.md).

## Component licenses

- **AGPLv3:** OwlSpace server, embedded browser app and Cloudflare Gateway adapter. A separate commercial licensing path is available from OwlFoundry.
- **BSD-3-Clause:** `owlspace-types`, `owlspace-client`, `owlspace-cli` and the public site.

See the [component matrix and license files](https://github.com/owlfoundry/owlspace#components-and-licenses).
