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

[`.github/workflows/site.yml`](../.github/workflows/site.yml) implements an organization-branch Cloudflare Workers preview-to-production flow backed by GitHub Environments:

- **PR checks (no secrets):** Pull requests (including from external forks) run only the `build` job (`pnpm check`, `pnpm build`, `pnpm check:worker`) with zero Cloudflare credentials.
- **Branch previews (`site-preview` environment):** Pushing to an organization branch (`preview/*`, `feat/*`, `fix/*`, `docs/*`, `ci/*`, `chore/*`) touching `site/` uploads an isolated Cloudflare Worker version via `wrangler versions upload --preview-alias <branch-alias>` (zero impact on production `owlspace.app`). CI publishes the preview URL and all 5 locale links to the GitHub Actions Step Summary, the native GitHub Environment Deployment link, and (if a PR is open for the branch) a sticky PR comment.
- **Production deployment (`site-production` environment):** Squash-merging to `main` deploys `site/dist` to the `owlspace-site` Worker (`https://owlspace.app`) using environment-scoped least-privilege `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` secrets restricted exclusively to `main`.
