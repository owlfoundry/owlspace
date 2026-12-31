# Contributing to OwlSpace

This checkout contains the architecture specification and repository tooling. Start with the [specification](spec/README.md) and the relevant [engineering standards](DEVELOPMENT.md).

## Contribution workflow

1. Search existing issues and pull requests. Use the appropriate issue form for a bug, proposal, or question. Discuss material changes to authority, compatibility, or deployment before writing them into the accepted specification.
2. Make a focused change on a branch. Update affected contracts, guides, and tests together when those surfaces exist.
3. Run the [local checks](#local-validation), review the diff, and open a pull request using the repository template.

Report vulnerabilities privately using [SECURITY.md](SECURITY.md). Follow the [code of conduct](CODE_OF_CONDUCT.md) in public discussions and reviews.

## Local validation

Install [Rust](https://rustup.rs/) (pinned by `rust-toolchain.toml`), Node.js 24, [pre-commit](https://pre-commit.com/#install), and Docker. The Web Push and signed webhook interop tests use the OpenSSL CLI to issue ephemeral TLS certificates. Run `corepack enable pnpm` to use the pnpm version pinned in each Node package's `package.json`. Run `make install` once to install Git hooks and fetch locked Rust and Node dependencies.

| Command                 | Purpose                                                                                            |
| ----------------------- | -------------------------------------------------------------------------------------------------- |
| `make format`           | Apply `cargo fmt --all` and pre-commit formatters.                                                 |
| `make lint`             | Run pre-commit checks, private-key detection, rustfmt, and Markdown link checks.                   |
| `make lint-workflows`   | Validate GitHub Actions workflows with actionlint in Docker.                                       |
| `make test-scripts`     | Run repository tooling and release script tests.                                                   |
| `make migrations-check` | Validate Core migration filenames and version uniqueness.                                          |
| `make compose-check`    | Validate self-host Docker Compose manifests.                                                       |
| `make release-check`    | Verify `0.0.0-dev` version sentinels and `cargo package` tarballs for all workspace crates.        |
| `make docker-build`     | Build the local `owlspace-server` Docker image and run the PostgreSQL 17 smoke test.               |
| `make rust-check`       | Run `cargo fmt --check` and `cargo clippy --all-targets --all-features -D warnings`.               |
| `make rust-test`        | Run Rust workspace unit and integration tests (Docker PostgreSQL optional).                        |
| `make test-pg`          | Run Rust workspace tests against one required PostgreSQL 17 instance.                              |
| `make contracts`        | Export OpenAPI 3.1 contracts and regenerate `web/` and `worker/` TypeScript types.                 |
| `make contracts-check`  | Export OpenAPI 3.1 contracts and fail on TypeScript contract drift.                                |
| `make deny`             | Run `cargo-deny` advisory, license, ban, and source checks (requires `cargo-deny`).                |
| `make web-check`        | Run ESLint, Prettier, strict `tsc`, and Node unit tests for the embedded PWA.                      |
| `make web-build`        | Build the embedded PWA Vite bundle.                                                                |
| `make worker-check`     | Run ESLint, Prettier, and strict `tsc` checks for `deploy/cloudflare/worker/`.                     |
| `make docs-install`     | Install locked VitePress and Worker dependencies for `docs/`.                                      |
| `make docs-dev`         | Preview the English and Simplified Chinese documentation at `/docs/`.                              |
| `make docs-build`       | Build the documentation into `docs/.vitepress/dist/docs/`.                                         |
| `make docs-check`       | Build both locales, verify the Worker asset layout and sitemap, and dry-run Wrangler.              |
| `make site-check`       | Run Astro typecheck, ESLint, and Prettier checks for `site/`.                                      |
| `make site-build`       | Build `site/` and dry-run validate the Cloudflare Worker bundle.                                   |
| `make dev-up`           | Start local PostgreSQL 17 (`dev/compose.yml`; override `OWLSPACE_DEV_POSTGRES_PORT` per worktree). |
| `make check`            | Run repository, workflow, script, Rust lint, contract, PWA, Worker, site, and docs checks.         |

Choose focused checks for the changed behavior and affected consumers. Report what ran and any missing coverage, including checks blocked by unavailable infrastructure. Repository CI runs the [checks selected for the changed inputs](spec/10-pwa-ui-operations-and-tech-stack.md#repository-ci-dispatch).

`make test-pg` starts a disposable PostgreSQL 17 container unless `OWLSPACE_TEST_POSTGRES_URL` points to an existing test instance. Use a dedicated instance and a PostgreSQL superuser: the suite creates test databases, roles, and a shared `owlspace_template_<migration-fingerprint>` database. Without PostgreSQL, ordinary `cargo test` can skip database-backed integration tests and still pass. Report PostgreSQL coverage only when those tests ran against a real instance.

Source builds of `owlspace-server` require the bundle produced by `make web-install web-build`. The packaged crate already includes the bundle; no Node.js process runs during Cargo compilation.

`make web-check` includes pure Node tests. After `make web-build`, run `pnpm --dir crates/owlspace-server/web run test:dist` to check the complete asset manifest and CSP invariants. Use local browser inspection for visual review; the repository test suite does not start a browser.

Run `make gateway-contract-test` to exercise the Rust Gateway and local Wrangler against the same Core fixture.

Stage new files before running the hooks so they see them. If a hook changes a file, review and stage the changes, then rerun the checks. Hooks check common file errors (including private keys) and run `cargo fmt --all` when a Rust file under `crates/` matches. `rumdl` formats Markdown and checks relative links and cross-file heading anchors across the repository.

[Repository CI](.github/workflows/ci.yml) runs hygiene and workflow validation on draft and ready pull requests and pushes to `main`. [PR Title](.github/workflows/pr-title.yml) checks the conventional title on draft and ready pull requests. Drafts defer component checks; marking a pull request ready starts the applicable checks and reports the required `CI Gate`. For CLI and Client changes, Linux native and CLI end-to-end tests always run on ready pull requests and `main` pushes; Windows also runs unless the changes are confined to [reviewed portable inputs](spec/10-pwa-ui-operations-and-tech-stack.md#repository-ci-dispatch). With GitHub-hosted `macos-latest` temporarily paused, dedicated Apple Silicon hardware runs the macOS native suite and the Release workflow retains its macOS builds and installer smoke tests. Check that changed Mermaid diagrams parse. Follow `.editorconfig` and `.rumdl.toml`, and preserve the license files verbatim.

## Writing issues and pull requests

Agents must follow the writing guidance in this section when drafting or updating Issue and PR titles and bodies. Human contributors may adapt it at their discretion; existing contribution and validation gates still apply.

Before creating an Issue through browser, CLI (`gh issue create`), or API, read the applicable template under [`.github/ISSUE_TEMPLATE/`](.github/ISSUE_TEMPLATE/) and follow its structure explicitly rather than substituting commit or PR title conventions.

Start the opening description (the Issue problem field or PR `## Summary`) with a concise explanation that a reader unfamiliar with prior discussion can understand immediately: the triggering scenario, the problem and its impact, and the desired or resulting before/after behavior.

- In Issues, distinguish observed behavior, desired outcomes, and proposed solutions or open decisions. Label uncertain causes and proposed flows explicitly.
- In PRs, explain final before/after behavior and material authority, wire compatibility, storage, security, or deployment effects. Keep the description and visuals aligned with the final diff as scope changes. Avoid work logs or file inventories as substitutes for explaining the change.
- For PR validation, briefly explain how changed behavior was verified (focused regression tests, real PostgreSQL 17 or browser checks, and material gaps or known limitations). Use GitHub Checks as the source of routine CI, formatting, and hook status instead of pasting routine CI logs into the body; include exact commands only when helpful for reproduction or review.
- Keep credentials and private data out of logs, screenshots, examples, and attachments.

### Visuals, diagrams, and UI screenshots

Choose the smallest visual that makes the change easy to review:

- **Architecture, protocol, and state flows:** Add a focused GitHub-native `mermaid` diagram showing only the participants, steps, or states needed to understand the change. Keep facts separate from proposals.
- **Visible UI changes (`crates/owlspace-server/web/` or `site/`):** The PR description must show each affected user journey in order, with a screenshot of each step on desktop and mobile. When visual styling changes, show the affected steps in both light and dark themes where supported. Use a compact Markdown table or a numbered list, and include the live `https://<branch-alias>.preview.owlspace.app` preview URL when `site/` changes. Redact credentials and private data before uploading screenshots to GitHub or embedding publicly accessible image links. Keep temporary screenshot files out of Git.
- **Local contract or matrix comparisons:** Use a short `diff` snippet, table, or shallow tree when comparing defaults, endpoints, or options.

Place each visual next to the brief prose it supports, and scale detail to the change rather than filling every format.

### PR labels

[PR Labels](.github/workflows/pr-labels.yml) automatically adds changelog labels when a PR is opened or marked ready for review (metadata-only, without checking out PR code):

| Title type                                          | Label           |
| --------------------------------------------------- | --------------- |
| `feat`, `perf`                                      | `enhancement`   |
| `fix`, `revert`                                     | `bug`           |
| `docs`                                              | `documentation` |
| `chore`, `refactor`, `test`, `ci`, `build`, `style` | `chore`         |

A `!` in the title or a `BREAKING CHANGE:` / `BREAKING-CHANGE:` footer adds `breaking-change`. Existing category labels are preserved on later edits; if a PR's scope changes, adjust labels directly with `gh pr edit` so generated release notes classify it accurately. Use `skip-changelog` only for non-breaking PRs that should be omitted from release notes; breaking changes are always retained.

### Commit and squash titles

Use Conventional Commit syntax for commit subjects and the pull request title used for the squash commit:

```text
<type>(<scope>[+<scope>...])[!]: <summary>
```

Scopes: `server`, `cli`, `types`, `client`, `web`, `site`, `worker`, `spec`, `docs`, `repo`, and `all`. Use `+` for a change spanning specific scopes, `all` for a genuinely repository-wide change, and `!` for a breaking change. Start the summary with a lowercase verb and omit the final period. Write outcome-led summaries that read cleanly as standalone changelog bullets rather than editing activity or vague verbs (`refine`, `align`, `simplify`).

```text
fix(server+worker): preserve earlier scheduler alarms
chore(repo): add repository contribution checks
```

### Agent attribution

Do not add an agent as a Git `Co-authored-by:` commit trailer. If an agent materially wrote or modified changes in a PR, begin the PR body with a visible Markdown blockquote before `## Summary` naming the agent tool, exact model ID, and responsible human GitHub username:

```markdown
> This pull request includes changes prepared by <agent tool> using `<model ID>` on behalf of @<human GitHub username>.
```

Confirm unknown tool or model details instead of guessing. The PR checklist records whether the human author has reviewed and understood the changes.

## Specification and documentation

Write canonical content in English. Keep accepted contracts under `spec/`; keep proposals, alternatives under discussion, and progress in issues and pull requests. Put each invariant in its owning chapter and link to it from affected summaries. Use Mermaid to show topology, message sequences, or state transitions.

Root guides describe the repository as it exists today. Mark planned capabilities as design, and add commands and user procedures when contributors can run them. Validate links and diagrams before review.

## Releases

Keep source crate versions and internal exact dependencies at the `0.0.0-dev` sentinel on `main`. Do not commit release version bumps; the [Release workflow](.github/workflows/release.yml) injects the canonical version into `Cargo.toml` and `Cargo.lock` inside an ephemeral checkout.

Use canonical SemVer `X.Y.Z` for stable releases or `X.Y.Z-rc.N` (`N >= 1`, no leading zeros) for release candidates. To rehearse a release, run **Release** from GitHub Actions with the intended `version` and `dry_run: true`. Download the `release-assets` artifact within one day and check it with `sha256sum --check --strict SHA256SUMS`. The rehearsal runs the native installers, server builds, OpenAPI export, and local PostgreSQL 17 image smoke without attestations or publication.

For a release that needs an unattended-upgrade gate, add an entry keyed by the exact release version in `scripts/release/upgrade-policy.json` before cutting the ref. For example, `{"0.17.0": {"breaking": true, "min_auto_upgrade_from": "0.16.0"}}`. The two gates are independent: `breaking` requires manual upgrade for everyone, while `min_auto_upgrade_from` sets a version floor. Rehearsals, release branches, and version tags read the same policy from the commit they build. Versions without an entry publish `false` and `null`.

Cloud and the official download mirror are synchronized separately after OSS publication. Trigger a real OSS release from a verified `main` commit by pushing a release branch (or tag):

```bash
# Preferred branch-push trigger (ephemeral branch is removed automatically after release succeeds):
git push origin main:refs/heads/release/v0.1.0

# Equivalent direct tag trigger:
git tag v0.1.0 && git push origin v0.1.0
```

When triggered:

1. **Validation & Changelog:** Verifies `origin/main` ancestry (for branch triggers), the published migration baseline against `origin/main`, tag immutability, and `0.0.0-dev` sentinels, then renders structured release notes from Git first-parent history and PR labels (`breaking-change`, `enhancement`, `bug`, `documentation`, `chore`, `skip-changelog`, automatically applied by [PR Labels](.github/workflows/pr-labels.yml)). Optional curated highlights can be placed at `.github/release-notes/v<version>.md`. Preview notes locally with:

   ```bash
   python3 scripts/release/generate_changelog.py --version 0.1.0 --offline
   ```

2. **Native Binaries & API Contracts:** Builds and tests six native `owlspace` targets: statically linked Linux musl (`x86_64`, `aarch64`), macOS (`x86_64`, `aarch64`), and Windows MSVC (`x86_64`, `aarch64`). Separate Linux GNU builds produce `owlspace-server` for `amd64` and `arm64`. The `amd64` job exports exact-version Browser, Machine, Internal, and Webhook OpenAPI 3.1 JSON files.

3. **crates.io Publication:** Publishes in dependency order (`owlspace-types` -> `owlspace-client` -> `owlspace-cli` -> `owlspace-server`) using crates.io Trusted Publishing (OIDC via `rust-lang/crates-io-auth-action@v1`) inside the protected `release` GitHub Environment (restricted to `release/v*` branches and `v*` tags), with zero long-lived registry secrets. Publication is checksum-idempotent on reruns.

4. **Container Images (`ghcr.io/owlfoundry/owlspace`):** Packages the already-compiled native Linux `amd64` and `arm64` binaries into a non-root `debian:trixie-slim` image with `tini` (zero Rust compilation under QEMU), smoke-tests against PostgreSQL 17, and pushes `<version>` (plus `latest` for stable releases; release candidates never advance `latest`). Pushes to `main` touching Rust or Docker inputs publish `ghcr.io/owlfoundry/owlspace:dev` via [Development Images](.github/workflows/images.yml).

5. **GitHub Release:** Publishes the immutable `v<version>` GitHub Release with release notes, native archives, `install.sh`, `install.ps1`, `release-manifest.json`, all four OpenAPI contracts, both release-pinned Compose manifests and their environment and TOML templates, and `SHA256SUMS`. GitHub Artifact Attestations record SLSA build provenance for the final release files.

## Licensing

Contributions follow the component's license: [BSD 3-Clause](LICENSE-BSD-3-Clause) for the types, client, CLI, and public site; [AGPLv3](LICENSE) for the server, embedded PWA, and Cloudflare Worker. See the [component matrix](README.md#components-and-licenses) for the split and the separate commercial licensing path.
