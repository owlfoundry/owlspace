---
name: spec-writing
description: Author, polish, review, or reorganize accepted technical contracts under spec/, including domain models, lifecycles, APIs, protocols, ownership, security, and compatibility. Use when a task changes, streamlines, or evaluates those contracts; ordinary implementation details do not require a spec rewrite.
---

# Specification Authoring

Maintain `spec/` as the current, internally consistent accepted design for OwlSpace. Follow `AGENTS.md`, [CONTRIBUTING.md](../../../CONTRIBUTING.md), and [DEVELOPMENT.md](../../../DEVELOPMENT.md).

## Establish Authority

Read [spec/README.md](../../../spec/README.md) and the numbered chapters that own changed concepts (`spec/01` through `spec/10`). Search affected terms, states, schemas, and claims across `spec/`. If a change crosses the open-core boundary (tenancy mode, extension seams, hosted routing, or commercial metadata), check the sibling `owlspace-cloud/spec/` contracts when available in the workspace.

Use the accepted outcome supplied by the user or concluded discussion. Do not infer a new product or architecture decision from implementation behavior alone. Keep unresolved proposals, rejected alternatives, and progress tracking out of `spec/` (those belong in GitHub Issues and PRs).

## Choose the Owner

Each durable fact has one owning chapter. Update that owner first, then affected summaries, reading paths, and incoming links. Preserve established terms and ownership unless the accepted change replaces them.

Read [structure-and-template.md](references/structure-and-template.md) when reorganizing sections, splitting documents, or structuring a new contract. Ordinary edits can retain the existing chapter structure.

- Keep top-level component boundaries and crate dependency direction in `spec/02-domain-and-crate-boundaries.md`.
- Keep identity, permissions, tenancy modes, and privacy boundaries in `spec/03-identity-permissions-and-privacy.md`.
- Keep PostgreSQL tables, lock ordering, and commit fences in `spec/08-storage-and-migrations.md`.
- Keep HTTP, WebSocket, and MCP contracts and the CLI surface map in `spec/09-http-ws-cli-and-mcp-contracts.md`.
- Keep local CLI and daemon contracts under `spec/cli/`; keep shared executor and thread isolation rules in `spec/07-daemon-and-agent-integrations.md` and preserve its existing anchors.
- Keep PWA, site, scheduling/hibernation, and tech-stack contracts in `spec/10-pwa-ui-operations-and-tech-stack.md`.

Do not renumber stable `spec/01..10` chapters casually or create placeholder stubs.

## Write the Contract

Write the resulting design in present tense with testable statements. Explain purpose, ownership, authority, and observable behavior. Include applicable data types, lifecycle and completion boundaries, failure/cancellation/retry/unknown-outcome semantics, security, compatibility, and verifiable invariants.

Read [domain-modeling-and-naming.md](references/domain-modeling-and-naming.md) when adding or reshaping concepts, schemas, identities, revisions, epochs, leases, or shared terms. Derive models from representative flows before drafting fields or endpoints.

- Rust DTOs in `owlspace-types` and generated OpenAPI own exact HTTP wire shapes; the forward-only SQL files under `crates/owlspace-server/migrations/` own the physical PostgreSQL schema. Keep conceptual schemas clearly distinguished from exact wire or SQL declarations.
- Omit private structs, internal helper traits, and implementation details that can change without affecting observable behavior, authority, security, or compatibility.
- Use Mermaid diagrams (never ASCII diagrams) and compact tables when they clarify topology, sequences, or state transitions. Keep diagrams, tables, and prose semantically aligned.

## Write Direct, Anti-Defensive Prose

Keep every material technical detail, bound, error code, and invariant while cutting defensive boilerplate, PR-diff residue, and walls of prose:

- **Preserve normative exclusions; cut defensive filler.** Retain hard security boundaries, authority limits, state preconditions, and compatibility constraints. Remove obvious non-effects and PR-scope disclaimers.
- **Prefer direct positive statements over habitual contrast.** Avoid routine `"X, not Y"`, `"X rather than Y"`, and `"instead of X"` when a direct rule states the exact contract. Reserve contrastive phrasing for genuine confusion traps between adjacent authorities or failure modes.
- **State authority and verification directly.** State what operation commits a durable fact and which separate state, event, or query establishes completion.
- **Reserve `never` and `must not` for real invariants.** Use them for strict security, authority, or compatibility rules rather than rhetorical emphasis.
- **Refactor on append; avoid walls of prose.** Keep paragraphs focused (2–4 sentences). Break dense sections into subsections, short bullet lists, or compact tables instead of appending unrelated sentences onto an existing paragraph.
- **Factor shared rules once and avoid restating foreign owners.** Link to the owning chapter with a relative Markdown anchor instead of duplicating schemas, state machines, or field tables.

## Check Consistency and Validate

- Search changed terminology across `spec/` and root guides (`README.md`, `DEVELOPMENT.md`, `CONTRIBUTING.md`, `AGENTS.md`) and update stale summaries and incoming links.
- Verify one owner for each fact, consistent Workspace/Organization scoping, consistent revision/epoch/lease fencing, and explicit open-source versus Cloud boundaries.
- Format and validate changed files:

```bash
make lint
git diff --check -- spec
```

`make lint` runs `rumdl` formatting, relative link verification, cross-file heading anchor validation, and Markdown table alignment (`MD060`). Confirm changed Mermaid diagrams parse cleanly. Report validation and any unresolved cross-repo decisions accurately.
