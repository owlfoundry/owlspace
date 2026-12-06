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

## Locales

- `/` — English (`en`, canonical `x-default`)
- `/zh/` — Simplified Chinese (`zh-CN`)
- `/ja/` — Japanese (`ja`)
- `/pt-br/` — Brazilian Portuguese (`pt-BR`)
- `/es/` — Spanish (`es`)

## Deployment

Merges to `main` touching `site/` trigger [`.github/workflows/site.yml`](../.github/workflows/site.yml), which validates types, linting, formatting, Astro static build, and Wrangler dry-run before deploying `site/dist` to Cloudflare Workers Static Assets (`CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` repository secrets).
