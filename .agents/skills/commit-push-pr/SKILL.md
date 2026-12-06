---
name: commit-push-pr
description: Prepare focused commits, push branches, and create or update GitHub pull requests when requested. Perform only the stages authorized by the user; a commit-only request does not include pushing or opening a PR.
---

# Commit, Push, and Pull Request

Complete the requested Git/GitHub handoff under `AGENTS.md` and [CONTRIBUTING.md](../../../CONTRIBUTING.md). Preserve existing authorization across follow-ups. Do not add Issue creation, reviewer requests, PR merges, releases, or deployments unless authorized. Do not start a separate code review subagent unless requested.

## Inspect and Prepare

- Inspect `git status --short --branch`, the diff, untracked files, and relevant remotes. Separate intended changes from unrelated work, secrets, local configuration, caches, and generated artifacts.
- Resolve the requested stages from context: commit-only ends after committing; push-only may use an existing commit; opening a PR normally includes the necessary branch, commit, and push. Ask only when the intended content or destination is materially ambiguous.
- When continuing a [worktree-pr](../worktree-pr/SKILL.md) task, keep its selected worktree, branch, and PR base throughout this handoff; do not return to the original checkout or create another worktree.
- Use a short descriptive branch matching the allowed prefix conventions (`feat/`, `fix/`, `docs/`, `ci/`, `chore/`, `preview/`). Do not push directly to `main`.
- GitHub operations use `gh`. On first use for a target, confirm the repository with `gh repo view --json nameWithOwner,url,defaultBranchRef`. If `gh` is unavailable or unauthenticated, complete local preparation and report the missing prerequisite without substituting browser automation or raw APIs.

## Validate the Intended Change

Follow [Local validation](../../../CONTRIBUTING.md#local-validation). Reuse successful results whose relevant inputs remain unchanged and rerun affected checks after fixes. Never bypass Git hooks.

- Stage new files with `git add -N <paths>` before running `make lint` so `pre-commit` inspects them.
- Run `git diff --check` before staging. Stage explicit intended paths and review `git diff --cached --stat`.
- Run `make lint-workflows` whenever `.github/workflows/**` changes.
- Run `make rust-check` and affected Rust/PostgreSQL tests whenever `crates/**` or `Cargo.*` changes.
- Run `make contracts-check` whenever OpenAPI types or generated TS clients change.
- Run `make web-check` / `make worker-check` / `make site-check` / `make compose-check` for their respective surfaces.
- Run `make test-scripts` whenever `scripts/**` changes.

## Commit

Use an English Conventional Commit subject matching [Commit and squash titles](../../../CONTRIBUTING.md#commit-and-squash-titles):

```text
<type>(<scope>[+<scope>...])[!]: <summary>
```

Canonical scopes: `server`, `cli`, `types`, `client`, `web`, `site`, `worker`, `spec`, `docs`, `repo`, and `all`. Use `+` for a change spanning specific scopes, `all` for a genuinely repository-wide change, and `!` for a breaking change. Start the summary with a lowercase verb and omit the trailing period.

Do not create empty or duplicate commits, add agent co-author trailers, or invent attribution. If hooks rewrite files, inspect and stage only intended changes before committing again. Rewrite existing history only when explicitly authorized.

## Push

Confirm the destination remote and branch, then push with upstream tracking:

```bash
git push -u origin HEAD
```

Do not force-push by default. Use `--force-with-lease` only when the concrete history rewrite is explicitly authorized. Note that pushing `site/**` changes to an allowed organization branch automatically deploys an isolated preview on `https://<branch-alias>.preview.owlspace.app` (unless the branch's PR is marked Draft).

## Create or Update the PR

Check for an existing open PR for the confirmed head/base so updates do not create duplicates:

```bash
gh pr view --json number,url,state,isDraft,title
```

If no open PR exists, create one targeting `main`. Preserve an existing PR's draft state; create a ready PR unless the user requests a draft. Draft PRs skip code CI and automatic `site/` preview deployments; marking a PR ready starts the applicable checks.

Because `owlfoundry/owlspace` enforces squash-only merges using the PR title as the squash commit subject, the PR title is validated by `.github/workflows/pr-title.yml` and becomes the changelog entry on `main`:

- Use the exact `<type>(<scope>[+<scope>...])[!]: <summary>` format and canonical scopes.
- Describe the observable outcome rather than editing activity or vague verbs (`refine`, `align`, `simplify`). Read the summary without its prefix as a standalone changelog bullet before submitting.

Examples (use only when supported by the diff):

| Too vague or implementation-led | Outcome-led summary                                       |
| ------------------------------- | --------------------------------------------------------- |
| refine scheduler handling       | preserve earlier wake alarms across concurrent core runs  |
| simplify preview workflow       | remove preview workers on PR close or conversion to draft |

[PR Labels](../../../CONTRIBUTING.md#pr-labels) automatically applies changelog labels on opening and readiness. If a PR's scope changes later, inspect its labels and update only the relevant ones with `gh pr edit`.

Follow [Writing issues and pull requests](../../../CONTRIBUTING.md#writing-issues-and-pull-requests) for PR body structure, visuals, concise validation evidence, and [Agent attribution](../../../CONTRIBUTING.md#agent-attribution):

- Start with scenario, problem, and before/after behavior (avoid work logs or raw file lists).
- Add the smallest helpful visual: a focused `mermaid` diagram for non-trivial flows or state transitions; before/after or desktop/mobile screenshots (plus the `preview.owlspace.app` link for `site/`) for visible `web/` or `site/` UI changes; concise prose alone for small fixes. Never commit temporary review screenshots into Git.
- Include the agent attribution blockquote before `## Summary` when an agent materially authored or edited the changes.
- Keep `## Validation` concise: state how changed behavior was verified and any material gaps without pasting routine CI or hook output.
- Read `.github/pull_request_template.md`, preserve its required headings and checklist items, remove unused placeholders, link related issues only when applicable, and mark only verified checklist items. Pass multiline bodies with `--body-file` using a temporary file outside the repository. Do not claim a missing check passed or omit a known blocker.

Inspect `gh pr checks` once after creating or updating the PR. Report CI as pending, passing, or failed; wait or monitor only when requested.

## Handoff

Report only the completed/requested stages: branch and commit, push result, PR link/title, validation and current CI state, plus concrete blockers.
