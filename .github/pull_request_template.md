<!-- If an agent materially wrote or modified the changes, add a visible attribution blockquote before Summary naming the agent tool, model ID, and responsible human. Follow https://github.com/owlfoundry/owlspace/blob/main/CONTRIBUTING.md#agent-attribution. -->

## Summary

<!-- Agents must follow https://github.com/owlfoundry/owlspace/blob/main/CONTRIBUTING.md#writing-issues-and-pull-requests; human contributors may adapt this guidance. Start with the scenario, problem, and before/after behavior. Call out effects on authority, wire compatibility, storage, security, or deployment. -->

<!-- Add a small Mermaid diagram when it clarifies a flow or state transition. -->

## UI screenshots

<!-- Required for visible changes in crates/owlspace-server/web/ or site/. Organize screenshots by user journey and show each step on desktop and mobile. For visual styling changes, show both light and dark themes where supported. Redact credentials and private data; upload screenshots to GitHub or embed public image links. Do not commit temporary screenshots. Include the preview URL for site/ changes. Remove this section only when there are no visible UI changes. -->

## Related issues

<!-- Link related issues. Use `Closes #123` only when the change resolves the issue; remove unused placeholders. -->

## Validation

<!-- Briefly explain how the changed behavior was verified and note any material gaps or known limitations. Use GitHub Checks for routine CI/hook status rather than pasting routine logs; include exact commands only when helpful for reproduction or review. -->

## Checklist

- [ ] The PR title and labels accurately describe the change for generated release notes ([guidelines](https://github.com/owlfoundry/owlspace/blob/main/CONTRIBUTING.md#commit-and-squash-titles)).
- [ ] The change follows the [engineering standards](https://github.com/owlfoundry/owlspace/blob/main/DEVELOPMENT.md) for affected boundaries.
- [ ] Affected contracts, docs, and automation are updated; tests cover changed behavior where applicable.
- [ ] For any visible UI change, the PR includes step-by-step user journey screenshots on desktop and mobile, with light and dark theme coverage for styling changes where supported.
- [ ] Security, compatibility, and migration effects are explained where relevant.
- [ ] AI-generated changes were reviewed and understood by the human author.
