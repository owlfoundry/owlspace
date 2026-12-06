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

## Preview and deployment

[`.github/workflows/site.yml`](../.github/workflows/site.yml) implements a standard Cloudflare Workers preview-to-production flow:

- **PR previews (same-repository branches):** Non-draft pull requests from branches in `owlfoundry/owlspace` upload an isolated Cloudflare Worker version via `wrangler versions upload --preview-alias pr-<number>` (zero impact on production traffic, never exposing secrets to external forks) and post/update a sticky PR comment with direct links to all 5 locales.
- **Production deployment:** Squash-merging to `main` deploys `site/dist` to the `owlspace-site` Worker (`owlspace.app`) using least-privilege `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` repository secrets.
