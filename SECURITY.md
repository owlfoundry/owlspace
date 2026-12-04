# OwlSpace security policy

## Report a vulnerability

Use [GitHub private vulnerability reporting](https://github.com/owlfoundry/owlspace/security/advisories/new). Keep suspected vulnerabilities out of public issues and discussions while they are being assessed.

Include the affected commit or release, component or endpoint, expected and observed behavior, and the impact. Explain which Workspace, credential, or transport boundary is affected. Use synthetic data in a minimal reproduction and redact credentials, session cookies, enrolled Machine details, and private Card or file contents.

## Security model

- [Identity, permissions, and privacy](spec/03-identity-permissions-and-privacy.md) defines human, Agent, and Machine authority, and separates Machine dispatch from data access.
- [Storage and migrations](spec/08-storage-and-migrations.md) defines Workspace-scoped persistence, revision and lease fences, and recovery.
- [HTTP, WS, CLI, and MCP contracts](spec/09-http-ws-cli-and-mcp-contracts.md) defines ingress admission, private Gateway/Core calls, and credential separation.

## Supported versions

OwlSpace is at the specification and repository setup stage. There are no supported software releases yet.
