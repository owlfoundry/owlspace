# Contributing to OwlSpace

The architecture specification and repository foundation are in place. Application code, build commands, and CI will arrive with implementation. Start with the [specification](spec/README.md) and the relevant [engineering standards](DEVELOPMENT.md).

## Contribution workflow

1. Search existing issues and pull requests. Use the appropriate issue form for a bug, proposal, or question. Discuss material changes to authority, compatibility, or deployment before writing them into the accepted specification.
2. Make a focused change on a branch. Update affected contracts, guides, and tests together when those surfaces exist.
3. Run the [local checks](#local-validation), review the diff, and open a pull request using the repository template.

Report vulnerabilities privately using [SECURITY.md](SECURITY.md). Follow the [code of conduct](CODE_OF_CONDUCT.md) in public discussions and reviews.

## Local validation

Install [pre-commit](https://pre-commit.com/#install), then run from the repository root:

```sh
pre-commit install
pre-commit run --all-files
```

Stage new files before running `--all-files` so the hooks see them. If a hook fixes a file, review and stage the result, then rerun the checks. Hooks check common file errors, format Markdown with `mdformat`, and run `cargo fmt --all` when a Rust file under `crates/` matches. The Rust hook is skipped while the workspace has no source code.

Check that changed relative Markdown links and fragments resolve, and that changed Mermaid diagrams parse. Follow `.editorconfig` and `.mdformat.toml`. Preserve the text of the license files verbatim.

## Writing issues and pull requests

Lead with the scenario, observed problem, and impact. For a bug, include the smallest reproduction, expected behavior, and affected revision or release. For a proposal, describe the desired outcome, constraints, and relevant alternatives. Keep credentials and private data out of logs, examples, and attachments.

In a pull request, explain the resulting behavior, link the issue when applicable, and report the checks run and any meaningful gaps. Call out changes to compatibility, security, and operations. Add a small Mermaid diagram when it explains the change more clearly than prose.

### Commit and squash titles

Use Conventional Commit syntax for commit subjects and the pull request title used for the squash commit:

```text
<type>(<scope>[+<scope>...])[!]: <summary>
```

Scopes: `server`, `cli`, `types`, `client`, `web`, `worker`, `spec`, `docs`, `repo`, and `all`. Use `+` for a change spanning specific scopes, `all` for a genuinely repository-wide change, and `!` for a breaking change. Start the summary with a lowercase verb and omit the final period.

```text
fix(server+worker): preserve earlier scheduler alarms
chore(repo): add repository contribution checks
```

## Specification and documentation

Write canonical content in English. Keep accepted contracts under `spec/`; keep proposals, alternatives under discussion, and progress in issues and pull requests. Put each invariant in its owning chapter and link to it from affected summaries. Use Mermaid to show topology, message sequences, or state transitions.

Root guides describe the repository as it exists today. Mark planned capabilities as design, and add commands and user procedures when contributors can run them. Validate links and diagrams before review.

## Licensing

Contributions follow the component's license: [BSD 3-Clause](LICENSE-BSD-3-Clause) for the types, client, and CLI; [AGPLv3](LICENSE) for the server, embedded PWA, and Cloudflare Worker. See the [component matrix](README.md#components-and-licenses) for the split and the separate commercial licensing path.
