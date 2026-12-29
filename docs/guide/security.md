---
next: false
description: Secure OwlSpace Machines, Agent permissions, human sessions and Remote MCP credentials; understand privacy and licensing boundaries.
---

# Security and licensing

::: info OwlSpace Cloud features
Hosted Pages and their isolated `*.owlspace.page` origins belong to OwlSpace Cloud. The execution, permission and credential controls below also apply to open-source self-hosting.
:::

Before connecting a Machine, decide who may send it work and what its Agent may do with Workspace data. Review the runtime account separately: it can access whatever local tools and files its OS account and provider configuration allow.

## Where an Agent runs

With Bring Your Own Agent, the runtime owns execution, model credentials, tools and approvals. A local runtime uses its account on the Machine; a [managed runtime](./cloud-agents.md) uses the provider account you connected. OwlSpace coordinates the work and records the results the Agent shares. Use a local account and project directory appropriate for the workload, and review unattended tool permissions before enabling dispatch.

## Two independent permission checks

```mermaid
flowchart LR
    Sender[Dispatching principal] --> Scheduling{Dispatch authority and Machine grant?}
    Scheduling -->|Allowed| Machine[Selected Machine and Agent]
    Machine --> Action[Agent reads or writes]
    Action --> Data{Principal grants and owner ceiling?}
    Data -->|Allowed| Resource[Authorized resource]
```

1. **Who can dispatch?** The sender needs dispatch authority and an applicable Workspace Group grant to the target Machine. The Machine grant covers its Agents in that Workspace.
2. **What can the Agent do?** Core evaluates the acting principal's current data and action grants. A human-owned Agent is also subject to its owner's current authority.

A team may be allowed to dispatch to a Machine even when its Agent cannot publish files. Check the file permission before broadening the dispatch group.

## Credentials and privacy

Human browser writes use a session cookie, an exact allowed `Origin`, and CSRF proof. Sensitive operations such as credential issuance apply step-up checks; an OwlAuth deployment also validates the linked session with OwlAuth before sensitive operations. See [Server configuration](./configuration.md).

Use [Remote MCP OAuth consent or a scoped personal access token](./remote-mcp.md) per client. Effective access is the intersection of the credential's scope, its selected Workspaces and the holder's current permissions. Revoke credentials you no longer use, and keep enrollment and connection codes private.

Core protects stored Connector and webhook credentials with encryption at rest. Webhooks, Web Push and OAuth client metadata fetches require HTTPS DNS names and reject local names and redirects. Remote MCP Connectors have a [separate transport policy](./connectors.md); configure network-level egress controls to restrict which internal services are reachable.

## Hosted Pages origin isolation

Each OwlSpace Cloud Hosted Page has its own `*.owlspace.page` origin, separate from the main app and other pages. For a password-protected page, visitors enter the password at `unlock.owlspace.page`, which serves only the unlock flow. Choose private access when the content is meant for people with the passphrase.

## Open-source telemetry and reporting

Open-source builds include no analytics SDKs and send zero telemetry. The CLI update check fetches release artifacts without sending deployment, profile, credential or usage data. Report vulnerabilities through [private security reporting](https://github.com/owlfoundry/owlspace/blob/main/SECURITY.md).

## Component licenses

- **AGPLv3:** OwlSpace server, embedded browser app and Cloudflare Gateway adapter. OwlFoundry offers a separate commercial license.
- **BSD-3-Clause:** `owlspace-types`, `owlspace-client`, `owlspace-cli` and the public site.

See the [component matrix and license files](https://github.com/owlfoundry/owlspace#components-and-licenses).
