# Specification Structure and Contract Template

Use this reference when adding sections, splitting contracts, or updating navigation under `spec/`. Adapt the structure to the subject rather than treating headings as a mandatory checklist.

## Information Hierarchy

| Layer                | Owns                                                                                |
| -------------------- | ----------------------------------------------------------------------------------- |
| `spec/README.md`     | System overview, authority summary, chapter index, and reading order                |
| `spec/01..10-*.md`   | Cohesive numbered architecture, domain, protocol, storage, security, and UI clauses |
| Root `DEVELOPMENT.md`| Engineering rules and testing standards derived from `spec/`                        |

Update an existing chapter when the change refines its contract. Split or add a chapter only when a surface has distinct authority, lifecycle, and consumers that would otherwise mix unrelated responsibilities.

## Adaptive Section Shape

Explain design position and boundaries first, then select only the sections that apply:

```markdown
# <Contract Name>

## Design Position

<What the contract is, why the boundary exists, and which layer is authoritative.>

## Boundaries

<Ownership, scope, and links to adjacent chapters.>

## <Core Model or Contract>

<Conceptual schema, field meanings, relationships, and authority.>

## <Flow or Lifecycle>

<Observable interactions, legal transitions, and independent completion boundaries.>

## Failure Semantics

<Observable outcomes, cancellation, retries, reconciliation, and unknown effects.>

## Compatibility

<Version axes, additive/breaking behavior, and migration owner.>

## Trade-offs

<Costs of the accepted design and the owner that absorbs them.>

## Invariants

<Testable statements that implementations and reviews can verify.>
```

## Choose a Representation

- Use an ownership table when Gateway, Core, Daemon, PWA, and PostgreSQL participate in one flow. Separate local observations from durable PostgreSQL commits.
- Use state diagrams (Mermaid `stateDiagram-v2`) for durable lifecycles with explicit transition preconditions and terminal states.
- Use sequence diagrams (Mermaid `sequenceDiagram`) for cross-boundary handshakes, wakeup delivery, and presigned file transfers.
- Use failure tables distinguishing failure before commit from unknown outcome after external side effects.

## Navigation and Terminology

Link a foreign concept to its owning chapter on first material use using a relative Markdown link and section anchor. Summaries state the local binding rule without duplicating the owner's full schema, state machine, or field table.

Keep paragraphs concise (2–4 sentences), preserve existing heading anchors referenced elsewhere, and validate links and table alignment with `make lint`.
