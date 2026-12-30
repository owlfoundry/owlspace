---
name: worktree-pr
description: Start a task in a Git worktree under .worktrees/ from freshly fetched origin/main, implement and validate it, then use commit-push-pr to open or update a PR. Use when the user requests worktree-based development or an isolated task-to-PR workflow; continue follow-ups in the same worktree.
---

# Worktree to Pull Request

Own workspace preparation and continuity; [commit-push-pr](../commit-push-pr/SKILL.md) owns the Git/GitHub handoff. Follow `AGENTS.md` and [CONTRIBUTING.md](../../../CONTRIBUTING.md). Keep implementation with the current agent unless parallel work is requested.

A request to complete a task in a worktree and open a PR covers preparation, implementation, validation, commit, push, and PR creation. A workspace-only request stops after preparation. Preserve authorization across follow-ups; opening a PR does not authorize merging it.

## Select and Create the Worktree

Inspect `git status --short --branch`, `git remote -v`, and `git worktree list --porcelain`. Identify the primary checkout and any existing worktree for this task. Keep its path and branch in the task context so follow-ups reuse it rather than starting over.

For a new task:

1. Confirm `origin` is the intended repository and fetch it with `git fetch origin`. Use the updated `origin/main`, not local `main` or the current branch. If fetching fails, report the blocker rather than silently using a stale base.

2. Choose a short descriptive branch matching the preview-allowed prefix conventions (`feat/<slug>`, `fix/<slug>`, `docs/<slug>`, `ci/<slug>`, `chore/<slug>`, or `preview/<slug>`) and a `<primary>/.worktrees/<task-slug>` path within the Environment's accessible files and shell scope. Keep all task worktrees under the primary checkout, even when starting from another worktree. If the branch or path already exists, inspect it and reuse it only when it belongs to this task; otherwise choose a distinct name.

3. Ensure `/.worktrees/` is ignored in the primary checkout. The repository's `.gitignore` owns this rule.

4. Create the worktree and record its starting commit:

   ```bash
   git worktree add --no-track -b <branch> <primary>/.worktrees/<task-slug> origin/main
   git -C <primary>/.worktrees/<task-slug> rev-parse HEAD
   ```

Unrelated changes in the original checkout can stay in place. Do not stash, reset, or copy them into the new worktree. If this task depends on existing uncommitted work or commits outside `origin/main`, agree on how to carry them over before proceeding.

## Work in the Selected Worktree

Use the selected worktree explicitly for file paths, command working directories, validation, and Git/GitHub operations. A shell `cd` does not change later tool calls. Read the checkout's applicable guidance before editing.

Implement the requested task and validate according to [Local validation](../../../CONTRIBUTING.md#local-validation). Prepare only the dependencies needed for the work; do not copy private `.env` files or symlink another checkout's `node_modules` or `target/`. Stop any temporary dev server or Docker database started during validation before handoff.

## Frontend Screenshot Evidence

For `site/` or `crates/owlspace-server/web/` UI changes, include screenshots of the affected rendered UI in the PR body when visual behavior changes. Capture representative states (such as light and dark themes or desktop and mobile viewports) from the task worktree after final edits; inspect the images for correctness and sensitive data. Keep capture files outside the repository and reuse valid screenshots when visible inputs have not changed.

Upload screenshots as GitHub-native attachments through `gh`, not external image hosts:

```bash
repo=$(gh repo view --json nameWithOwner --jq .nameWithOwner)
repository_id=$(gh api "repos/$repo" --jq .id)
screenshot=/absolute/path/to/screenshot.png
upload_result=/absolute/path/to/screenshot-upload.json

gh api --method POST \
  -H 'Content-Type: application/octet-stream' \
  -H 'Accept: application/vnd.github+json' \
  "https://uploads.github.com/user-attachments/assets?name=screenshot.png&content_type=image/png&repository_id=$repository_id" \
  --input "$screenshot" > "$upload_result"
```

Read the returned JSON `url`, embed `![Descriptive screenshot caption](<returned-url>)` in the PR body, and verify the saved PR references the attachment URLs. Do not commit screenshots as source assets.

## Hand Off to commit-push-pr

Read and follow [commit-push-pr](../commit-push-pr/SKILL.md) in the same worktree. Carry forward the selected path, branch, starting commit, intended repository, PR base `main`, change scope, validation results, and authorized stages. Reuse valid checks rather than repeating them for handoff.

Report the worktree path alongside the commit and PR result. Leave the worktree and branch available for follow-up changes; PR creation does not require cleanup or synchronization of the primary checkout.

## After an Authorized Merge

When the user explicitly authorizes merging this PR, use `gh pr merge --squash --delete-branch` without bypassing required checks. Confirm that the PR is actually merged before synchronizing.

1. Fetch `origin` and inspect the primary checkout's status and branch.
2. If the primary checkout is clean and on `main`, fast-forward it with `git -C <primary> merge --ff-only origin/main`. If it is on another branch or dirty, preserve it and report what blocks synchronization rather than stashing, resetting, or rebasing it.
3. Verify the task worktree is clean and its branch tip matches the merged PR's head. Preserve dirty worktrees or unmerged local commits.
4. From the primary checkout, remove the clean worktree with `git worktree remove <task-worktree>` and delete the merged local branch with `git branch -D <task-branch>` (squash merges rewrite the commit SHA, so `-d` may report unmerged even after verifying the branch tip matched the merged PR head).

Report the merge, synchronization, and cleanup outcomes separately.
