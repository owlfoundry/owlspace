---
name: audit-repository-consistency
description: Audit a repository or revision range for spec-code gaps, inconsistent shared concepts, semantic duplication, and removable code. Use for repository consistency or architecture-conformance reviews; report evidence-backed findings and remediate only when requested.
---

# Repository Consistency Audit

Determine whether accepted contracts under `spec/` match actual behavior, shared concepts have consistent owners, and retained code paths still serve a purpose. Prefer consequential, proven findings over search matches.

## Scope and Evidence

Follow `AGENTS.md`, [CONTRIBUTING.md](../../../CONTRIBUTING.md), and [DEVELOPMENT.md](../../../DEVELOPMENT.md). Read [spec/README.md](../../../spec/README.md) and the owning `spec/01..10` chapters for the surfaces under review.

Keep audits read-only unless remediation is requested. Accepted specifications define intended behavior; code and tests establish actual behavior. Do not copy implementation drift into `spec/` to hide a mismatch.

## Resolve the Audit Basis

- Default to the current worktree, including staged, unstaged, and relevant untracked changes. Record the full `HEAD` commit ID and whether local changes are included.
- For a branch or PR review without an explicit base, compare against the merge base with `origin/main` and state the resolved commits.
- For a targeted audit (for example `site/`, `spec/`, or one crate), stay within that scope plus directly affected owners and consumers.

## Trace the Relevant System

Inventory files with `rg --files` or `git ls-files`; locate owning specs, schemas, migrations, wire DTOs, HTTP/WS adapters, frontend surfaces, tests, and CI workflows.

Follow each material concept end to end:

```text
specification -> owlspace-types / SQL migration -> Core use cases / persistence
              -> Gateway / CLI / PWA / Worker -> CI / tests
```

## Audit Passes

### 1. Specification and Implementation Alignment

Trace accepted entities, defaults, states, authority rules, failure semantics, and compatibility boundaries in both directions. Classify gaps as stale specification, implementation drift, incomplete implementation, missing accepted contract, intentional private detail, or unresolved design.

### 2. OwlSpace Architecture Invariants

Check every changed or audited surface against OwlSpace's core boundaries:

- **Gateway vs Core:** Gateway has zero PostgreSQL connections, zero business policy, and answers local keepalives without waking Core.
- **Durable storage:** PostgreSQL is the sole mutable authority; no session-level state, no `LISTEN/NOTIFY`, no database business triggers; transactions stay short and release locks before external I/O or streams.
- **Scoping & fencing:** Every durable join and mutation is scoped to its Organization or Workspace and preserves `revision`, `connection_epoch`, and `lease` fences.
- **Permissions:** Machine dispatch grants and principal data/action grants remain orthogonal; fleet and project-directory views follow current Workspace and Machine authority.
- **Contracts & licenses:** `owlspace-types` owns wire DTOs and OpenAPI exports; `owlspace-types`, `owlspace-client`, `owlspace-cli`, and `site/` stay BSD-3-Clause with zero server coupling; no private commercial rules, secrets, or telemetry leak into open-source `owlspace`.
- **Scheduling & hibernation:** No fixed high-frequency background polling loops that defeat Core/database scale-to-zero.

### 3. Consistency, Duplication, and Removable Code

Look for competing definitions of IDs, errors, state transitions, configuration keys, or preview/CI helper logic. Preserve deliberate isolation across crates, languages, and security boundaries. Before marking code removable, verify static references, CLI/env/CI entry points, generated assets, and migration history.

## Validate and Report

Run the narrowest useful non-mutating checks (`make lint`, `make lint-workflows`, `make site-check`, or targeted `cargo test` when Rust crates exist). Avoid mutating formatters during read-only reviews.

Report actionable findings ordered by severity with:

- Target and baseline full commit IDs and worktree scope.
- Stable finding ID, category, severity, and confidence.
- Exact `spec/` and code evidence with file paths and line numbers.
- Actual versus required behavior, concrete consequence, owning component, and smallest coherent fix.

Keep unproven concerns separate from confirmed defects. If no actionable findings remain, state clearly what was examined and verified. When remediation is requested, use [spec-writing](../spec-writing/SKILL.md) for contract edits.
