# OwlSpace Public Site

Open-source multilingual public website for OwlSpace, built with Astro, React 19 islands, Tailwind CSS 4, and strict TypeScript, following [site/DESIGN.md](DESIGN.md) and the shared product primitives in [../DESIGN.md](../DESIGN.md). Licensed under [BSD 3-Clause](../LICENSE-BSD-3-Clause) and decoupled from `owlspace-server` (zero telemetry in open-source builds).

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

`pnpm check` includes scenario, Mechanism, and Saved Views tests. `pnpm build` uses Python 3 (standard library only) to parse generated HTML and XML, verifying all ten localized landing pages, two legal pages, forty-four guide pages, the 404 page, internal links, sitemap entries, `llms.txt`, and CSP-compatible HTML and assets.

## Landing composition

The landing page follows Northstar's v2.4 release. The live Board shows Builder picking up onboarding and waiting on a human decision while Scout reviews beta feedback. Scout pins the feedback notes and completes the prerequisite for Nora's release notes. The dark Mechanism theater explains Agent wakeups, live steering, shared context, human decisions, schedules, and Loop Guard. The Saved Views preview filters by decision or shows sub-cards, and the Channel and grouped Inbox link to the same onboarding Card. The hosting section explains where agents run and how they connect to team tools. It presents both OwlSpace Cloud and open-source self-hosting. The shared footer links to the community, source, specification, and legal pages in all ten locales.

The [public site design system](DESIGN.md) uses Geist display type, teal CTAs, and the ten semantic swatches of the [shared product design system](../DESIGN.md). The Astro pages and examples render to static HTML. An external entry hydrates the header and defers the Board, Mechanism, Saved Views, and CLI copy control until they approach the viewport. Motion illustrates state changes; reduced-motion visitors keep the manual controls without autoplay. The same-origin CSP in `public/_headers` blocks inline executable script and style; `theme-init.js` applies a saved theme before paint. JSON-LD is inert data. Open-source `site/dist` includes no tracking or third-party assets. Cloud builds may add deployment-owned analytics when assembling the pinned static output. See [canonical paths](../spec/10-pwa-ui-operations-and-tech-stack.md#canonical-paths) for the Cloud and self-host boundary.

### Static assembly slots

Cloud assembles its own pages from the pinned `dist` output. Locate each named slot exactly once on each applicable page; use HTML attributes and element boundaries as the contract. Attribute order, CSS classes, link order, section numbers, and copy can change independently. The site build retains its standalone links and labels. The assembler owns commercial copy, links, and scripts.

| Area            | Built HTML contract                                                                                                                                                                                                                                                                                                                                                                |
| --------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Shared shell    | `data-cloud-shell` marks `html` (`document`), `head` (`head`), the skip anchor (`skip-link`), the site `header` (`header`), and the site `footer` (`footer`) on every entry page. Use the marked head's `link[rel="stylesheet"]` set and semantic Open Graph locale metadata; append extra head assets after the existing stylesheets.                                             |
| Shared scripts  | `script[data-cloud-script="theme"]` and `script[data-cloud-script="header-controls"]` are external shell scripts. `locale-suggestion` is an additional external script on the English landing page; it pairs with the existing `[data-language-suggestion]` banner.                                                                                                                |
| Navigation      | `nav[data-cloud-nav="landing"]` contains independently marked anchors with values `mechanism`, `capabilities`, `deploy`, and `faq`. `nav[data-cloud-nav="guide"]` contains `overview` and `compare`. Add `header-nav--wrap` to either nav to keep an extended link set visible in a wrapping second row at narrow widths. Use `aria-current="page"` on the current link.           |
| Language menu   | `ul[data-cloud-languages]` in the marked header contains `a[data-locale]` per destination, with each locale code as the key. Landing pages have ten destinations; Guides have their published language alternatives. Legal pages omit the menu.                                                                                                                                    |
| Landing content | `a[data-cloud-hero-action="secondary"]` is the standalone secondary action. The existing `data-cloud-hero-links` and `data-cloud-hero-note` mark the empty inline slot and trust notes. Insert new landing sections before `section[data-cloud-section="faq"]`; set decorative index text on `span[data-cloud-section-index="faq"]` and `span[data-cloud-section-index="finale"]`. |
| Footer          | `ul[data-cloud-footer-product]` contains `li[data-cloud-footer-link="faq"]` as a stable insertion point. `li[data-cloud-footer-link="compare"]` marks the Guides comparison item and exposes its Guide locale `href` and `hreflang` on the enclosed link.                                                                                                                          |
| Privacy         | `p[data-cloud-privacy-notice]` marks the notice body in `/privacy/`; replace the paragraph contents without matching its text.                                                                                                                                                                                                                                                     |

The existing `data-cloud-cta` and `data-cloud-cta-label` anchors retain their slot order and plain-text labels. `node --test site/scripts/test-cloud-assembly.mjs` checks the built contract after `make site-build`.

Runtime logos in `public/runtimes/` are locally served. All runtime marks except Agent Foundation’s are from [Lobe Icons](https://github.com/lobehub/lobe-icons/tree/5034719d101444e1e5931831bdc1a858c9111f8a/packages/static-svg/icons) (MIT; inline presentation styles removed). The [a13n logo](https://github.com/converge-ai-labs/agent-foundation/blob/49c398ae52ec4394682ecc2fb1d393c6e8119138/frontend/packages/a13n-ui/src/brand/a13n-logo.svg) identifies Agent Foundation (Apache 2.0). Both license texts accompany the assets.

## Brand assets

Canonical OwlSpace Dual-Wing Owl icons, avatars, and standalone marks live in [`public/brand/`](public/brand/) (served publicly at `https://owlspace.app/brand/`). The canonical rounded SVG uses the Linen & Clay palette: `#efe5d1`, `#39322f`, and `#ae6043`. The embedded PWA (`crates/owlspace-server/web/public/`) and site root favicons are derived from this kit.

| Asset                          | Format / Size           | Intended use                                                                                          |
| ------------------------------ | ----------------------- | ----------------------------------------------------------------------------------------------------- |
| `owlspace-icon.svg`            | SVG (`100×100` viewBox) | Primary rounded-square icon (`favicon.svg`, web header)                                               |
| `owlspace-icon-flat.svg`       | SVG (`100×100` viewBox) | Compatibility URL for the now-solid primary icon                                                      |
| `owlspace-mark-dark.svg`       | SVG (`100×100` viewBox) | Transparent cocoa and clay mark for light surfaces                                                    |
| `owlspace-mark-light.svg`      | SVG (`100×100` viewBox) | Transparent linen and apricot mark for dark surfaces                                                  |
| `owlspace-mark-mono.svg`       | SVG (`100×100` viewBox) | Monochrome `currentColor` mark for single-color contexts                                              |
| `owlspace-icon-1024.png`       | PNG (`1024×1024` RGBA)  | Rounded-square master (macOS, App Store, marketing)                                                   |
| `owlspace-icon-512.png`        | PNG (`512×512` RGBA)    | PWA icon, desktop app icon, store listings                                                            |
| `owlspace-icon-192.png`        | PNG (`192×192` RGBA)    | Android, Google Search, standard PNG favicon                                                          |
| `owlspace-avatar-1024.png`     | PNG (`1024×1024` RGB)   | Full-bleed square avatar with circular-crop safe margin (Google Account, GitHub, X, Discord, YouTube) |
| `owlspace-avatar-512.png`      | PNG (`512×512` RGB)     | Full-bleed square avatar (GitHub App, Slack, Discord, Linear, Notion)                                 |
| `owlspace-avatar-dark-512.png` | PNG (`512×512` RGB)     | Full-bleed cocoa (`#39322f`) avatar variant                                                           |
| `owlspace-oauth-120.png`       | PNG (`120×120` RGB)     | Google Cloud OAuth consent screen exact `120×120` logo                                                |
| `owlspace-maskable-512.png`    | PNG (`512×512` RGB)     | W3C PWA maskable icon (mark inside 80% safe zone)                                                     |
| `owlspace-apple-touch-180.png` | PNG (`180×180` RGB)     | iOS Home Screen full-bleed touch icon                                                                 |
| `owlspace-mark-dark-512.png`   | PNG (`512×512` RGBA)    | Standalone transparent dark mark for light decks/docs                                                 |
| `owlspace-mark-light-512.png`  | PNG (`512×512` RGBA)    | Standalone transparent light mark for dark decks/docs                                                 |
| `favicon.ico`                  | ICO (`16`, `32`, `48`)  | Legacy browser and crawler multi-resolution fallback                                                  |

Regenerate all icon derivatives from `public/brand/owlspace-icon.svg` with Python, Pillow, and the librsvg GObject bindings (`python3-pil`, `python3-gi`, and `gir1.2-rsvg-2.0` on Debian):

```sh
python3 site/scripts/generate-brand-assets.py
python3 site/scripts/generate-brand-assets.py --check
```

Capture the English and Simplified Chinese sharing cards from a built site with `agent-browser` and Chromium:

```sh
make site-build
python3 -m http.server 48787 --bind 127.0.0.1 --directory site/dist
# In a second terminal:
node site/scripts/capture-social.mjs http://127.0.0.1:48787
```

The capture uses the interactive Board's decision beat and writes both 1200 × 630 PNGs to `site/public/`. Rebuild to include them in `dist`.

## Locales and SEO

Use `src/i18n/schema.ts` as the source of truth for locale metadata and `SiteCopy`. Each dictionary implements the full schema. The header language selector links to equivalent localized landing pages. Copy should read naturally in its locale; consult the [product glossary](src/i18n/GLOSSARY.md) before changing terms.

| Path      | Language                     | `lang`  | `hreflang` | Direction |
| --------- | ---------------------------- | ------- | ---------- | --------- |
| `/`       | English                      | `en`    | `en`       | LTR       |
| `/zh/`    | Simplified Chinese           | `zh-CN` | `zh-Hans`  | LTR       |
| `/zh-tw/` | Traditional Chinese (Taiwan) | `zh-TW` | `zh-Hant`  | LTR       |
| `/ja/`    | Japanese                     | `ja`    | `ja`       | LTR       |
| `/ko/`    | Korean                       | `ko`    | `ko`       | LTR       |
| `/es/`    | Spanish                      | `es`    | `es`       | LTR       |
| `/pt-br/` | Brazilian Portuguese         | `pt-BR` | `pt-BR`    | LTR       |
| `/fr/`    | French                       | `fr`    | `fr`       | LTR       |
| `/de/`    | German                       | `de`    | `de`       | LTR       |
| `/ar/`    | Arabic                       | `ar`    | `ar`       | RTL       |

Each landing page declares a self-canonical URL, the full bidirectional `hreflang` cluster plus `x-default` (`/`), localized title and description, Open Graph (`og:image`, `og:image:type`, `og:locale:alternate`) and Twitter/X card metadata (`@owlspace_app`, with localized `og-image-zh.png` for `/zh/` and `/zh/*`), PNG fallback icons (`favicon-192.png` and `apple-touch-icon.png`) alongside `favicon.svg`, and Schema.org `@graph` JSON-LD (`Organization`, `WebSite`, `SoftwareApplication`) with the page's language. `robots.txt` points to `/sitemap-index.xml`; `/sitemap.xml` redirects there; `/llms.txt` summarizes OwlSpace for AI search and agent tooling. Landing sitemap entries repeat the alternates. The sitemap omits `lastmod` without page-specific dates. On the English homepage the browser language may suggest another translation, but does not redirect visitors. The English-only Privacy Policy (`/privacy/`) and Terms of Service (`/terms/`) each have a canonical sitemap entry and do not use locale redirects or alternates. The error page is not indexed. During review, check all locales at 390, 1440, and 1920 pixels with both themes; verify Arabic column order and code direction, CJK wrapping, and longer French and German labels under the deployed CSP.

The editorial guides cover the `/compare/` hub and three detailed comparisons; Claude Code, Codex CLI, OpenCode, and Gemini CLI; cross-machine architecture and handoffs; Remote MCP; and runtime account isolation. They are available in English, Simplified Chinese (`/zh/`), Japanese (`/ja/`), and Brazilian Portuguese (`/pt-br/`). Edit the Markdown in [`src/content/guides/`](src/content/guides/) and the localized starter prompts in [`src/guides/agent-prompts.ts`](src/guides/agent-prompts.ts). Use the comparable page in each locale when adding internal links. Guides use their own four-language canonical, alternate, and sitemap cluster, with English as `x-default`. The shared footer points other locales to the English guides. Keep command blocks free of inline syntax highlighting so they render under the same-origin CSP.

## Preview and deployment

[`.github/workflows/site.yml`](../.github/workflows/site.yml) and [`.github/workflows/site-preview-cleanup.yml`](../.github/workflows/site-preview-cleanup.yml) implement an organization-branch Cloudflare Worker Previews lifecycle backed by two GitHub Environments (`site-preview` and `site-production`):

- **PR checks (no secrets):** Pull requests touching `site/**` (including from external forks) run only the `build` job (`pnpm check`, `pnpm build`, `pnpm check:worker`) with zero Cloudflare credentials. Backend-only changes do not trigger `site.yml`.
- **Branch previews (`site-preview` environment):** Pushing `site/**` changes to an organization branch (`preview/*`, `feat/*`, `fix/*`, `docs/*`, `ci/*`, `chore/*`) or running `workflow_dispatch` on that branch deploys an isolated Cloudflare Worker Preview (`wrangler preview --name <branch-alias>`) served on `https://<branch-alias>.preview.owlspace.app` (`workers.dev` disabled; preview `robots.txt` set to `Disallow: /` and edge `X-Robots-Tag: noindex, nofollow` enforced on `*.preview.owlspace.app`). CI posts the preview URL and all locale links to the GitHub Actions Step Summary, the native GitHub Environment Deployment link, and (if a PR is open) a sticky PR comment.
- **Automatic cleanup, quota guardrail & 7-day TTL (`site-preview` environment):** `site-preview-cleanup.yml` removes a branch's Worker Preview when the branch is deleted (including automatic branch deletion on PR merge). Closing a PR or converting it to Draft does not delete its preview. The alias includes a hash of the original branch name so distinct branches with the same readable prefix use different previews. Pushes to a branch with an open Draft PR skip preview deployment automatically (`workflow_dispatch` still deploys on demand). Preview deployments and cleanup share a write queue. A daily scheduled sweep (and `workflow_dispatch`) removes confirmed orphans after a 15-minute grace period and previews inactive for more than 7 days; branch deletion cleanup skips branches that have been recreated. Before creating a new preview, `site.yml` checks active previews against a guardrail cap (`PREVIEW_WARN_COUNT=15` warning, `PREVIEW_MAX_COUNT=20` hard block with PR comment/summary notice, while updates to existing branch previews remain allowed). Pushing a new `site/**` commit or triggering `Site` via `workflow_dispatch` on a ready branch recreates its preview under the same URL.
- **Production deployment (`site-production` environment):** Production `https://owlspace.app` is assembled and served by the private `owlfoundry/owlspace-cloud` repository (keeping open-source `site/dist` strictly zero-telemetry). Squash-merging `site/**` changes to `main` mints a short-lived GitHub App installation token (`OWLSPACE_CLOUD_APP_ID` / `OWLSPACE_CLOUD_APP_PRIVATE_KEY`, scoped strictly to `owlfoundry/owlspace-cloud`) and sends `repository_dispatch` (`site-updated`, carrying `github.sha`) so `owlspace-cloud` builds the exact merged commit and updates `https://owlspace.app` automatically.
