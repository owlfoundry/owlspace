# OwlSpace Design System

This document defines the shared visual language, interaction craft, token architecture, and multilingual public-site contract for OwlSpace. It governs every user-facing surface across the ecosystem:

- **Public site (`site/`):** Open-source multilingual landing page, interactive product showcase, architecture overview, and pricing/self-host comparison.
- **Embedded PWA (`crates/owlspace-server/web/`):** Installable Kanban workspace, Fleet management, Space Files browser, automation views, and inbox.
- **Downstream deployment consoles:** Optional extension surfaces (such as Cloud billing and operator consoles) that inherit the exact same tokens and interaction rules.

## 1. Visual philosophy

OwlSpace pairs **Linear-grade instrument craft** with **OwlFoundry's nocturnal obsidian-forest and mineral-paper identity**:

- **Precision over decoration:** Hierarchy comes from 3–4 subtle surface tonal steps, crisp `1px` hairlines, disciplined typography, and exact spacing—never heavy drop shadows, neon gradients, frosted blur gimmicks, or generic SaaS illustrations.
- **Nocturnal focus, daylight clarity:** Dark mode (*Nocturnal Watch*) is the flagship presentation for the landing page and power users, anchored by deep obsidian-forest surfaces and luminous Foundry Teal (`#2dd4bf`). Light mode (*Mineral Paper*) is a first-class daytime theme inheriting OwlFoundry's `#f7faf9` paper canvas, `#13201c` deep ink, and `#0f766e` Foundry Teal so transitions between `owlfoundry.org`, OwlAuth sign-in, and OwlSpace feel seamless.
- **Show real product craft:** The public site demonstrates OwlSpace through live, interactive product vignettes (miniature Kanban boards, Agent wakeup states, Blocking Gates, DAG dependency edges, Machine fleet pulse, and CLI snippets) built from the exact same CSS tokens and component grammar as the app.
- **High signal, low noise:** Every pixel on a Card or Fleet row earns its space. Workflow mechanics (who owns the next action, whether an Agent is running, whether a human Blocking Gate needs a decision) are scannable in under half a second.
- **Keyboard-first, instantaneous feedback:** Every frequent workflow action is reachable from the keyboard (`Cmd/Ctrl+K`, single-key shortcuts, roving focus) with snappy `120ms–180ms` transitions and optimistic UI updates.

## 2. Color tokens and dual-theme system

All surfaces define semantic CSS custom properties on `:root` (`data-theme="dark"` and `data-theme="light"`). Components never reference raw hex codes directly.

### Core surface and ink tokens

| Token                  | Dark (*Nocturnal Watch*)      | Light (*Mineral Paper*) | Usage                                             |
| ---------------------- | ----------------------------- | ----------------------- | ------------------------------------------------- |
| `--owl-canvas`         | `#0b1110`                     | `#f7faf9`               | Page and app shell background                     |
| `--owl-sidebar`        | `#0f1715`                     | `#f1f5f3`               | Navigation rail, secondary panels, code chrome    |
| `--owl-surface`        | `#131d1a`                     | `#ffffff`               | Cards, modals, elevated sheets, interactive demos |
| `--owl-surface-raised` | `#182522`                     | `#f9fbfa`               | Hover cards, popovers, command palette            |
| `--owl-surface-hover`  | `#1d2c28`                     | `#edf4f1`               | Interactive row and button hover state            |
| `--owl-border`         | `rgba(214, 225, 221, 0.10)`   | `#d6e1dd`               | Default `1px` structural hairline                 |
| `--owl-border-strong`  | `rgba(214, 225, 221, 0.22)`   | `#83978f`               | Active inputs, focused cards, strong dividers     |
| `--owl-ink`            | `#eef5f2`                     | `#13201c`               | Primary headings and body text                    |
| `--owl-muted`          | `#9ab0a8`                     | `#3a4b45`               | Secondary descriptions and metadata               |
| `--owl-subtle`         | `#6e857d`                     | `#586a63`               | Captions, timestamps, placeholders, muted icons   |
| `--owl-accent`         | `#2dd4bf`                     | `#0f766e`               | Primary CTA, focus rings, active Agent pulse      |
| `--owl-accent-hover`   | `#5eead4`                     | `#0b5f59`               | Primary CTA hover                                 |
| `--owl-accent-ink`     | `#071714`                     | `#ffffff`               | Text/icon placed directly on `--owl-accent`       |
| `--owl-accent-soft`    | `rgba(45, 212, 191, 0.12)`    | `#dff4ef`               | Selected states, soft highlight pills             |
| `--owl-accent-border`  | `rgba(45, 212, 191, 0.34)`    | `#99d5cc`               | Accent pills, active focus borders                |

### Semantic status tokens

| Token                  | Dark (*Nocturnal Watch*)      | Light (*Mineral Paper*) | Domain meaning                                   |
| ---------------------- | ----------------------------- | ----------------------- | ------------------------------------------------ |
| `--owl-success`        | `#34d399`                     | `#067647`               | `done`, online Machine/Agent, passed checks      |
| `--owl-success-soft`   | `rgba(52, 211, 153, 0.12)`    | `#ecfdf3`               | Success badge fill                               |
| `--owl-warning`        | `#fbbf24`                     | `#b45309`               | `blocked` Blocking Gate attention beacon         |
| `--owl-warning-soft`   | `rgba(251, 191, 36, 0.12)`    | `#fff8e1`               | Blocking Gate card tint and decision bar         |
| `--owl-warning-border` | `rgba(251, 191, 36, 0.34)`    | `#dfc477`               | Blocking Gate left accent hairline               |
| `--owl-info`           | `#60a5fa`                     | `#175cd3`               | `review`, informational handoff notices          |
| `--owl-info-soft`      | `rgba(96, 165, 250, 0.12)`    | `#eff6ff`               | Review pill fill                                 |
| `--owl-danger`         | `#f87171`                     | `#b42318`               | Irrecoverable failure, revocation, destructive   |
| `--owl-danger-soft`    | `rgba(248, 113, 113, 0.12)`   | `#fff1f0`               | Error banner fill                                |

### Theme resolution contract

- **Public site (`site/`):** Defaults to `dark` unless the user has explicitly persisted a choice in `localStorage` (`owlspace-theme`). Provides a one-click header toggle with zero flash of wrong theme (using a small CSP-compliant external init script or deterministic CSS fallback without inline `'unsafe-inline'`).
- **Embedded PWA:** Supports `system`, `dark`, and `light`, defaulting to `system` (`prefers-color-scheme`) with instant switching and persisted user preference.
- **Contrast floor:** Primary text maintains at least `7:1` contrast (WCAG AAA target); secondary metadata, labels, and interactive borders maintain at least `4.5:1` / `3:1` (WCAG AA).

## 3. Typography and multi-script legibility

Bundle variable fonts locally (never load fonts from third-party CDNs) to preserve strict CSP and zero-telemetry guarantees:

- **Primary UI & display sans (`--font-sans`):** `"Geist Variable", "PingFang SC", "Hiragino Sans", "Hiragino Kaku Gothic ProN", "Yu Gothic", "Noto Sans CJK SC", "Noto Sans CJK JP", "Microsoft YaHei", ui-sans-serif, system-ui, sans-serif`.
- **Technical monospace (`--font-mono`):** `"Geist Mono Variable", "SFMono-Regular", Consolas, ui-monospace, monospace` — used exclusively for Card IDs (`OPS-142`), `space://` paths, CLI commands, `cron` expressions, Machine IDs, versions (`v4`), and latency/counters.
- **Numeric discipline:** Apply `font-variant-numeric: tabular-nums` to column counts, timestamps, quota meters, pricing figures, and activity revisions so live updates never jitter layout.

### Type scale

| Role              | Size / Line-height                      | Weight | Tracking   | Usage                                                   |
| ----------------- | --------------------------------------- | ------ | ---------- | ------------------------------------------------------- |
| Display Hero      | `clamp(2.25rem, 5vw, 3.75rem)` / `1.06` | `600`  | `-0.035em` | Landing page H1 (`max-width: 18ch` Latin, balanced CJK) |
| Section Heading   | `clamp(1.5rem, 3vw, 2.25rem)` / `1.15`  | `580`  | `-0.025em` | Landing section titles                                  |
| App View Title    | `1.125rem` (`18px`) / `1.3`             | `580`  | `-0.015em` | Board title, Fleet title, Settings header               |
| Card Title        | `0.875rem` (`14px`) / `1.4`             | `520`  | `-0.005em` | Kanban card title and list row title                    |
| Body Copy         | `0.9375rem` (`15px`) / `1.6`            | `420`  | `0`        | Landing prose, Card descriptions, Markdown comments     |
| Compact UI / Meta | `0.75rem` (`12px`) / `1.35`             | `480`  | `0.01em`   | Column headers, badges, dependency chips, timestamps    |
| Micro Mono / ID   | `0.6875rem` (`11px`) / `1.2`            | `500`  | `0.02em`   | Card IDs, `space://` badges, keyboard hint caps         |

### Multi-script adjustments (`zh`, `ja`, `pt-br`, `es`)

- Relax negative letter-spacing (`letter-spacing: -0.01em` or `0`) and slightly increase line-height (`+0.08`) under `:lang(zh)` and `:lang(ja)` so dense CJK glyphs stay crisp and never crowd.
- Avoid fixed-width buttons or clipped single-line tabs that overflow under longer Spanish (`es`) and Brazilian Portuguese (`pt-br`) labels (typically 20–35% longer than English). Allow graceful wrapping or responsive grid tracks.

## 4. Layout, spacing, and elevation

- **Base grid:** `4px` spatial rhythm (`4, 8, 12, 16, 24, 32, 48, 64, 96`).
- **Corner radii:** Sharp-modern geometry—`6px` (`--radius-sm`) for buttons, badges, and inputs; `10px` (`--radius-md`) for Kanban cards and bento tiles; `14px` (`--radius-lg`) for modal sheets, command palette, and hero showcase frames.
- **Elevation model:** Never rely on muddy black drop shadows in dark mode. Differentiate layers via `--owl-canvas -> --owl-sidebar -> --owl-surface -> --owl-surface-raised`, crisp `1px solid var(--owl-border)`, and an optional subtle `1px` top inner highlight (`inset 0 1px 0 rgba(255, 255, 255, 0.04)`) on dark elevated panels.
- **App shell proportions:** Collapsible `232px` left navigation rail (Workspace switcher, Boards, Schedules & Triggers, Fleet, Space Files, Inbox with unread count), `48px` top command bar (breadcrumbs, quick filter pills, `Cmd+K` trigger, compact Fleet pulse indicator), and horizontally scrolling Kanban columns (`304px–320px` fixed column width on desktop; single-column swipeable view on mobile).
- **Landing page proportions:** Centered `max-width: 1180px` container with generous vertical rhythm (`96px–128px` between major sections) and clean `1px` hairline section grids.

## 5. OwlSpace signature domain grammar

These visual patterns make OwlSpace immediately recognizable as a human-and-agent coordination instrument rather than a generic issue tracker:

### 5.1 Human vs Agent identity grammar

- **Human principals:** Circular avatar (`border-radius: 9999px`) with initials or photo.
- **Agent principals:** Squircle badge (`border-radius: 6px`) carrying a compact runtime mark (Claude Code, Codex, OpenClaw, Antigravity, Agent Foundation, or OwlSpace Flow) and a status dot:
  - **Active / executing run:** `--owl-accent` (`#2dd4bf` / `#0f766e`) with a subtle `2s` breathing ring (disabled under `prefers-reduced-motion`).
  - **Online / ready:** Solid `--owl-success`.
  - **Offline / paused:** Muted `--owl-subtle` hollow ring.

### 5.2 Seven-category Kanban status icons

Every Column maps to one of the seven semantic categories from [spec/04](spec/04-kanban-state-machine-and-handoffs.md), represented by crisp `14×14` geometric vector icons (stroke `1.5px`):

| Category    | Icon geometry                        | Color token      |
| ----------- | ------------------------------------ | ---------------- |
| `backlog`   | Dashed circle                        | `--owl-subtle`   |
| `ready`     | Open circle                          | `--owl-muted`    |
| `active`    | Half-filled / arc-progress circle    | `--owl-accent`   |
| `blocked`   | Amber hexagon / pause gate glyph     | `--owl-warning`  |
| `review`    | Three-quarter circle / eye-ring      | `--owl-info`     |
| `done`      | Filled check circle                  | `--owl-success`  |
| `cancelled` | Slashed / X muted circle             | `--owl-subtle`   |

### 5.3 Blocking Gate attention beacon

- Dependency waiting (`ready` card waiting on unfinished `blocked_by` prerequisites) uses a quiet monochrome chip (`Blocked by 2`)—no alarm color.
- An open **Blocking Gate** (`blocked`) receives a `2px` left hairline in `--owl-warning`, a subtle `--owl-warning-soft` header wash, and an inline human decision strip (`Resolve -> Ready`, `Backlog`, `Cancel`) directly inside the Card header and Inbox item so decisions take one click.

### 5.4 Dependencies, comments, activity, and Space Files

- **Dependencies:** Compact chips showing prerequisite IDs and status glyphs; hovering or opening a Card reveals its immediate upstream/downstream DAG mini-map and `on_cancel` mode (`resolved` vs `done_only`).
- **Activity vs Comments:** Immutable `card_activity` workflow ticks render as compact single-line `12px` timeline rows; editable `card_comments` and handoffs render as full bordered Markdown cards with `edited` indicator, `space://` artifact pills (showing immutable version tag `v3`), and author human/Agent badge.
- **Fleet pulse strip:** Quiet monospace summary (`MacBook Pro · 2 agents · 14ms`, `Linux VPS · 1 agent`) showing online presence and attached Workspace pills at a glance.

## 6. Interaction, motion, and accessibility

- **Command palette & shortcuts:** `Cmd/Ctrl+K` opens global search and actions; single-key shortcuts (`C` new card, `J`/`K` move selection, `S` change status, `A` assign human or Agent, `G` then `B`/`F`/`I` jump to Board/Fleet/Inbox) are active whenever focus is outside text inputs, with a `?` shortcut sheet.
- **Motion discipline:** `120ms cubic-bezier(0.2, 0, 0, 1)` for hover/press/popover open; `180ms` for drawers and column transitions. Zero spring bounce, zero decorative page-load curtains. Respect `@media (prefers-reduced-motion: reduce)` everywhere by disabling pulses and collapsing transitions to instant state changes.
- **Keyboard & screen-reader accessibility:** Every interactive control uses native semantic HTML (`button`, `a`, `dialog`, `tablist`), visible `2px` `--owl-accent` focus rings (`:focus-visible`), full keyboard navigation for Kanban card moves (never drag-only), and proper `aria-live="polite"` regions for live invalidation and gate alerts.

## 7. Multilingual public site (`site/`) architecture and SEO

The public website lives open-source under `site/` in `owlfoundry/owlspace` (BSD-3-Clause, decoupled from `owlspace-server` and never embedded in self-hosted binaries):

- **Stack:** Astro static output (`output: "static"`, `inlineStylesheets: "never"`, `assetsInlineLimit: 0`) with **React 19 islands** (`@astrojs/react`) strictly for interactive product demos, **Tailwind CSS 4**, strict TypeScript, strict `Content-Security-Policy` without `'unsafe-inline'`, and **zero telemetry in open-source builds**. Using Astro + React 19 + Tailwind CSS 4 delivers zero-JS static HTML for multilingual SEO while sharing exact CSS tokens and UI component primitives with the React 19 + Tailwind CSS 4 embedded PWA.
- **Cloud assembly:** `owlspace-cloud` deploys the pinned `site/dist` output to `owlspace.app` via Cloudflare Workers Static Assets alongside `/app/*`, `/billing/*`, and `/admin/*`, keeping private analytics (`/ingest/*`) strictly inside `owlspace-cloud`'s deployment layer.

### Launch locales and URL structure

| Locale  | Language           | URL prefix | `<html lang>` | Notes                                        |
| ------- | ------------------ | ---------- | ------------- | -------------------------------------------- |
| `en`    | English (default)  | `/`        | `en`          | Canonical default (`hreflang="x-default"`)   |
| `zh`    | 简体中文           | `/zh/`     | `zh-CN`       | Idiomatic Simplified Chinese developer copy  |
| `ja`    | 日本語             | `/ja/`     | `ja`          | Natural Japanese engineering terminology     |
| `pt-br` | Português (Brasil) | `/pt-br/`  | `pt-BR`       | Natural Brazilian Portuguese developer copy  |
| `es`    | Español            | `/es/`     | `es`          | Neutral international Spanish developer copy |

- **Type-safe i18n dictionary:** Keep one strictly typed TypeScript translation schema (`site/src/i18n/schema.ts` + per-locale modules) so TypeScript fails the build if any locale misses a key. Never use machine-literal word-for-word translation; keep technical product nouns (`OwlSpace`, `OwlSpace Flow`, `BYOA`, `Kanban`, `Blocking Gate`, `Space Files`, `MCP`, `CLI`, `DAG`) consistent across locales.
- **Technical SEO & social sharing (X/Twitter ready):**
  - Emit complete `<link rel="canonical">`, full bidirectional `<link rel="alternate" hreflang="...">` cluster + `x-default`, localized `<title>` and `<meta name="description">`, Open Graph (`og:title`, `og:description`, `og:image`, `og:locale`), Twitter summary large image (`twitter:card="summary_large_image"`), localized `sitemap-index.xml`, `robots.txt`, and `SoftwareApplication` JSON-LD structured data.
  - Keep a crisp language switcher in the header and footer that navigates to the exact equivalent route in the chosen locale.

### Canonical URL path architecture (Cloud vs Self-Host)

| Surface                  | Cloud (`owlspace.app`)                                                | Self-Host (`space.example.com`)                        |
| ------------------------ | --------------------------------------------------------------------- | ------------------------------------------------------ |
| Default landing (`en`)   | `/`                                                                   | *(not served)*                                         |
| Localized landing        | `/zh/`, `/ja/`, `/pt-br/`, `/es/`                                     | *(not served)*                                         |
| App entry & PWA scope    | `/app/` (`id`/`start_url`/`scope`)                                    | `/` (`id`/`start_url`/`scope`)                         |
| Workspace / Board route  | `/app/{org}/{ws}/boards/{board}`                                      | `/{ws}/boards/{board}` (single fixed Organization)     |
| Auth & onboarding pages  | `/app/invite/{token}`                                                 | `/setup`, `/invite/{token}`, `/reset-password/{token}` |
| Cloud consoles (private) | `/billing/orgs/{id}`, `/admin/*`                                      | *(not present)*                                        |
| APIs & webhooks          | `/api/browser/v1/*`, `/api/machine/v1/*`, `/api/cloud/*`, `/ingest/*` | `/api/browser/v1/*`, `/api/machine/v1/*`               |

### Landing page information architecture (Cloud Coming Soon, no waitlist)

1. **Top navigation:** OwlFoundry/OwlSpace mark + wordmark, concise anchors (`How it works`, `Architecture`, `Self-Host & Cloud`, `Spec`), language switcher (`EN / 中文 / 日本語 / PT-BR / ES`), dark/light toggle, and `GitHub` CTA (once Cloud launches, signed-in visitors see a Linear/Vercel-style `Open App ->` `/app/` button driven by a non-secret boolean UI hint cookie rather than force-redirecting `/` away from public pages).
2. **Hero + interactive live board preview:** Clear positioning headline + honest status pill (`Open Source · Cloud Coming Soon`) + primary CTAs (`Explore on GitHub`, `Read Architecture Spec`) directly above an **interactive miniature OwlSpace workspace** where visitors can click cards, watch an Agent transition a task, resolve an amber Blocking Gate, inspect a `blocked_by` dependency, and view the live Machine Fleet bar.
3. **Core value Bento grid (interactive UI slices):**
   - Bring Your Own Agent across machines (unified multi-profile `owlspace daemon`, Claude Code / Codex / OpenClaw / Agent Foundation).
   - Active Kanban coordination (7 Linear-aligned categories, `blocked_by` DAG, Blocking Gates, ordered fallback chains like `[OwlSpace Flow, Local Agent]`).
   - Space Files (`space://` versioned artifacts with direct presigned transfer) & Card content version diffs.
   - Composable auth & Zero-telemetry self-host (single-org standalone with built-in email/password + batch role invite links, or OwlAuth OAuth/OIDC).
4. **CLI & developer ergonomics strip:** Copyable real commands (`owlspace enroll`, `owlspace daemon reload`, `owlspace integrate install`, `owlspace card`, `owlspace fs pull`) rendered in crisp dark terminal chrome.
5. **Self-Host vs OwlSpace Cloud (`Coming Soon`):** Clean side-by-side comparison—**Self-Host** (open source, single-organization standalone, zero telemetry, direct CTAs to GitHub and the Architecture Spec) alongside **OwlSpace Cloud** (managed B2B multi-organization hosting, OwlSpace Flow, Cloudflare edge + R2, clearly badged **Coming Soon** without premature dollar prices or fake waitlist forms).
6. **Footer:** Links to GitHub, Architecture Spec, OwlFoundry (`owlfoundry.org`), OwlAuth, license clarity (AGPLv3 server / BSD-3-Clause CLI, client, types, site), and locale links.
