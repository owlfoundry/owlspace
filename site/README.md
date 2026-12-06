# OwlSpace Public Site

Open-source multilingual public website for OwlSpace, built with Astro, React 19 islands, Tailwind CSS 4, and strict TypeScript, following [DESIGN.md](../DESIGN.md). Licensed under [BSD 3-Clause](../LICENSE-BSD-3-Clause) and decoupled from `owlspace-server` (zero telemetry in open-source builds).

## Local development

```bash
cd site
pnpm install
pnpm dev
```

## Quality checks and build

```bash
cd site
pnpm check
pnpm build
pnpm check:worker
```

## Locales and SEO

- `/` — English (`en`, canonical `x-default`)
- `/zh/` — Simplified Chinese (`zh-CN`)
- `/ja/` — Japanese (`ja`)
- `/pt-br/` — Brazilian Portuguese (`pt-BR`)
- `/es/` — Spanish (`es`)
- Sitemap: hosted directly on the same origin at `/sitemap-index.xml` (referenced by `/robots.txt`, with `/sitemap.xml` returning `301` to `/sitemap-index.xml`), including full `hreflang` + `x-default` alternates and deterministic `lastmod` timestamps derived from `site/src` Git history.

## Preview and deployment

[`.github/workflows/site.yml`](../.github/workflows/site.yml) and [`.github/workflows/site-preview-cleanup.yml`](../.github/workflows/site-preview-cleanup.yml) implement an organization-branch Cloudflare Worker Previews lifecycle backed by two GitHub Environments (`site-preview` and `site-production`):

- **PR checks (no secrets):** Pull requests touching `site/**` (including from external forks) run only the `build` job (`pnpm check`, `pnpm build`, `pnpm check:worker`) with zero Cloudflare credentials. Backend-only changes do not trigger `site.yml`.
- **Branch previews (`site-preview` environment):** Pushing `site/**` changes to an organization branch (`preview/*`, `feat/*`, `fix/*`, `docs/*`, `ci/*`, `chore/*`) or running `workflow_dispatch` on that branch deploys an isolated Cloudflare Worker Preview (`wrangler preview --name <branch-alias>`) served on `https://<branch-alias>.preview.owlspace.app` (`workers.dev` disabled; preview `robots.txt` set to `Disallow: /` and edge `X-Robots-Tag: noindex, nofollow` enforced on `*.preview.owlspace.app`). CI posts the preview URL and all 5 locale links to the GitHub Actions Step Summary, the native GitHub Environment Deployment link, and (if a PR is open) a sticky PR comment.
- **Automatic cleanup, quota guardrail & 7-day TTL (`site-preview` environment):** `site-preview-cleanup.yml` removes a branch's Worker Preview immediately whenever its PR is closed, its PR is converted to Draft, or its branch is deleted (including automatic branch deletion on PR merge), and updates any sticky preview comment so no dead link remains. Pushes to a branch with an open Draft PR skip preview deployment automatically (`workflow_dispatch` still deploys on demand). A daily scheduled sweep (and `workflow_dispatch`) also removes orphaned previews and previews inactive for more than 7 days. Before creating a new preview, `site.yml` checks active previews against a guardrail cap (`PREVIEW_WARN_COUNT=15` warning, `PREVIEW_MAX_COUNT=20` hard block with PR comment/summary notice, while updates to existing branch previews remain allowed). Pushing a new `site/**` commit or triggering `Site` via `workflow_dispatch` on a ready branch recreates its preview under the same URL.
- **Production deployment (`site-production` environment):** Squash-merging to `main` deploys `site/dist` to the `owlspace-site` Worker (`https://owlspace.app`) using environment-scoped least-privilege credentials restricted exclusively to `main`.
