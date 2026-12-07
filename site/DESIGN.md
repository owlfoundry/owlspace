# OwlSpace public site design system

This document defines the visual language, editorial typography, surface treatment, layout rhythm, and interactive showcase motion for the OwlSpace public website (`site/`). The [shared product design system](../DESIGN.md) owns the embedded PWA, Cloud consoles, semantic UI tokens, and the interior of every product preview.

## Visual direction and boundary

**Warm Editorial + Playful Humanist.** Pair a pure white editorial canvas, approachable serif display headlines, high-contrast neutral pill actions, and small geometric teammate marks with a large, live OwlSpace board showcase. The public site should feel welcoming and trustworthy to an entire small team—not only systems engineers.

Keep a clear boundary between the **marketing frame** and the **product interior**:

- **Marketing frame (owned here):** pure white light canvas, serif display headings, generous whitespace, pill buttons, soft tonal surfaces with diffused shadows, playful geometric teammate marks, native-color ecosystem icons, and a dark rounded closing banner.
- **Product preview interior (inherited from [`../DESIGN.md`](../DESIGN.md)):** neutral workspace surfaces, flat `1px`-hairline Cards, exact status icons, distinct identity shapes (circle for a person, rounded square for an Agent), amber reserved for Blocking Gates, and quiet dependencies. Never clutter the live Kanban preview with decorative color washes or extra marketing badges.

## Color and surfaces

Use site-scoped semantic tokens alongside the shared `--owl-*` tokens in [`src/styles/tokens.css`](src/styles/tokens.css). Preserve WCAG AA contrast in both light and dark themes.

### Neutral canvas and actions

| Role                                       | Light                          | Dark                           | Usage                                                                     |
| ------------------------------------------ | ------------------------------ | ------------------------------ | ------------------------------------------------------------------------- |
| Marketing canvas (`--site-canvas`)         | `#ffffff`                      | `#101012`                      | Primary page background for a crisp, airy editorial feel                  |
| Soft inset surface (`--site-surface-soft`) | `#f5f5f7`                      | `#18181c`                      | Secondary pills, switcher tracks, workflow stage frames, deployment cards |
| Primary CTA pill                           | `#18181c` fill / `#ffffff` ink | `#f1f1f3` fill / `#101012` ink | High-contrast neutral primary actions in header and hero                  |
| Secondary CTA pill                         | `#f2f2f5` fill / `#18181c` ink | `#222227` fill / `#f1f1f3` ink | Secondary actions and segmented switcher controls                         |
| Closing banner surface                     | `#141418` fill / `#f7f7f9` ink | `#1c1c22` fill / `#f7f7f9` ink | Full-width rounded footer CTA card with inverted white pill CTA           |

Keep navigation links, prose, metadata, and structural dividers strictly neutral black, white, and gray.

### Local playful accent palette

Use bright, friendly accents strictly as localized highlights for geometric teammate marks, active stage cues, and native ecosystem/runtime logos. Never paint headings, body copy, navigation, or dense Card borders with them.

| Token                    | Light     | Dark      | Role                          |
| ------------------------ | --------- | --------- | ----------------------------- |
| `--site-accent-amber`    | `#f5b82e` | `#f2c45a` | Warm yellow teammate accent   |
| `--site-accent-coral`    | `#f06a5c` | `#f4867a` | Coral teammate accent         |
| `--site-accent-sky`      | `#4ea3f1` | `#74b8f5` | Sky blue teammate accent      |
| `--site-accent-mint`     | `#34b888` | `#57cca0` | Mint green teammate accent    |
| `--site-accent-lavender` | `#9b7ef2` | `#b39cf6` | Soft lavender teammate accent |

### Geometry and elevation

- **Buttons and switches:** full pill (`999px`) across navigation CTAs, hero actions, availability chips, and scenario/step switchers.
- **Containers:** generous `16px–24px` radii on the hero product window, workflow stages, deployment cards, and the dark closing banner.
- **Depth:** prefer soft tonal background shifts (`#ffffff` vs `#f5f5f7`) and diffused elevation over heavy `1px` wireframes on outer marketing containers. Keep the interior product preview aligned with [`../DESIGN.md`](../DESIGN.md) hairlines and elevation.

## Typography

Mix an **editorial serif display voice** with **clean sans-serif UI and prose**. All fonts must be bundled locally under the site's strict `font-src 'self'` CSP—never load external font CDNs.

| Role                     | Family                                     | Size / line-height                            | Weight    | Tracking   |
| ------------------------ | ------------------------------------------ | --------------------------------------------- | --------- | ---------- |
| Hero display (`h1`)      | `--font-display` (bundled editorial serif) | `clamp(42px, 6vw, 84px)` / `1.04`             | `400–500` | `-0.03em`  |
| Section heading (`h2`)   | `--font-display`                           | `clamp(30px, 3.8vw, 52px)` / `1.1`            | `400–500` | `-0.025em` |
| Closing banner heading   | `--font-display`                           | `clamp(32px, 4.2vw, 56px)` / `1.08`           | `400–500` | `-0.025em` |
| Public prose and lede    | `--font-sans` (`Geist Variable`)           | `16–18px` / `1.55`                            | `420`     | `0`        |
| Nav, pills, and captions | `--font-sans`                              | `13–14px` / `1.4`                             | `500–550` | `0`        |
| Product preview interior | `--font-sans` / `--font-mono`              | Inherited from [`../DESIGN.md`](../DESIGN.md) | Inherited | Inherited  |

### Multilingual display typography

- **Latin locales (`en`, `es`, `pt-br`, `fr`, `de`):** use a locally bundled variable editorial serif (regular-to-medium weight, high legibility, warm humanist strokes) as `--font-display`.
- **CJK locales (`zh-CN`, `zh-TW`, `ja`, `ko`):** pair the bundled Latin serif with regional serif system stacks (`"Songti SC"`, `"STSong"`, `"Noto Serif CJK SC"` for `zh-CN`; `"Songti TC"`, `"Noto Serif CJK TC"` for `zh-TW`; `"Hiragino Mincho ProN"`, `"Yu Mincho"`, `"Noto Serif CJK JP"` for `ja`; `"AppleMyungjo"`, `"Noto Serif KR"` for `ko`), setting heading tracking to `0` and line-height to `1.18–1.25`. Preserve `word-break: keep-all` in Korean.
- **Arabic (`ar`, RTL):** use locally bundled Arabic typography (`Noto Sans Arabic Variable` or a locally bundled Arabic serif if added), with `0` negative tracking and `1.33–1.35` display line-height.

## Visual anchors and geometric teammates

- **Geometric teammate marks:** build minimal inline SVG characters from basic geometry (rounded rectangles, semicircles, simple expressive stroke eyes) using the `--site-accent-*` palette. Place them sparingly—flanking the hero status chip, accenting workflow steps, or framing the closing banner—so Agents feel like approachable teammates rather than opaque scripts. Keep every SVG static and CSP-safe (no inline `style` attributes).
- **Ecosystem runtime row:** display supported Agent runtimes (`Claude Code`, `Codex`, `OpenClaw`, `Antigravity`, `Agent Foundation`) cleanly beneath the hero actions using crisp, recognizable marks rather than grayed-out boxes.

## Page composition and narrative rhythm

Center the editorial frame inside a `1280px` max width (`16–32px` gutters). Avoid fragmenting one collaboration story into five disconnected single-feature cutouts. Follow a tight, four-act narrative arc:

1. **Header:** pure white sticky bar (`64px` height, gaining subtle frosted translucency and a hairline only after scroll). Brand mark at inline start, three short links centered, quiet secondary action + language + theme + dark pill primary CTA at inline end.
2. **Hero (Centered Editorial + Live Interactive Stage):**
   - Centered stack: small availability/status pill flanked by geometric teammate marks -> serif `h1` -> two-line muted subtitle -> dark primary pill + soft secondary pill -> compact ecosystem runtime row.
   - Directly below: a **full-width, large-radius (`20px–24px`), softly elevated interactive OwlSpace board** with a lightweight scenario/step bar.
3. **Consolidated Team Workflow (End-to-End Story):**
   - Replace isolated feature fragments (`assign`, `gate`, `dependencies`, `files`) with one cohesive **small-team delivery story** built around the same team and project.
   - Use a **stepped interactive or sticky narrative stage** (e.g., 3–4 concise steps paired with one persistent live preview or alternating left/right editorial blocks) that walks sequentially through:
     1. **Assign & wake** (humans and Agents share one board; assigning or moving to ready wakes the right Agent).
     2. **Pause for decisions** (Blocking Gate lands in the inbox; one human decision unblocks work without reading long chat transcripts).
     3. **Versioned handoffs & automatic unblocking** (pin a Space Files version, finish the card, and unlock dependent downstream work automatically).
     4. **Schedules & event triggers** (routine reports and follow-ups run on schedule or column transitions without manual babysitting).
4. **BYOA Execution Boundary, Deployment, and Closing Banner:**
   - **Execution boundary:** combine Fleet presence, local/managed runtimes, CLI/MCP access, and the Gateway/Core split into one scannable visual architecture and compact capability grid ("coordination on the board; execution, tools, and credentials stay on your machines").
   - **Deployment:** two calm soft-surface cards comparing Self-host and OwlSpace Cloud.
   - **Closing CTA banner:** a wide dark charcoal rounded card (`24px` radius) with a centered white serif display headline, white primary pill button, and quiet secondary link.

## Interactive motion and autoplay choreography

Motion should feel **light, responsive, and gently springy**—explaining real state transitions rather than adding decorative noise. All animations must comply with strict `style-src 'self'` / `script-src 'self'` CSP and disable cleanly under `prefers-reduced-motion: reduce`.

### Hero autoplay with seamless human takeover

- **Shared state machine:** drive the hero board through one deterministic React reducer that both the autoplay director and visitor clicks dispatch into. Every step is a real, valid workflow transition (for example: assign/pickup -> Blocking Gate -> human approval -> upstream completion unlocking a dependent card).
- **Visible progress and instant takeover:** display a subtle step/status bar in the showcase chrome indicating the active step and playback state. On the first pointer or keyboard interaction inside the board, immediately pause the timer **without resetting or jumping state**, hand full manual control to the visitor, and expose quiet `Resume` / `Reset` controls.
- **CSP-safe physical movement (FLIP + WAAPI):** when cards change columns or reorder, capture pre-commit rects and animate cards across columns via the native Web Animations API (`element.animate()` with GPU `transform` over `~420ms`, `cubic-bezier(0.2, 0, 0, 1)`). Pair this with precompiled CSS `@keyframes` toggled via `data-*` attributes or classes for subtle highlights (running Agent scan indicator, amber Blocking Gate pulse, unlocked dependency cue, activity log entrance). Never inject runtime `<style>` tags or SSR inline `style=""` attributes.
- **Micro-interactions:** subtle pill press scale (`~0.98`), gentle hover lift on teammate marks and cards, and one-shot scroll reveals (`~20px` rise + fade). Under `prefers-reduced-motion: reduce`, skip autoplay loops, FLIP transforms, and scroll offsets while keeping every interactive control fully usable.

## Copy voice and editorial discipline

Keep copy short, concrete, and free of internal architecture jargon. Each section gets one short serif heading and 2–3 lines of muted explanation. Lead with what changes in the team's workday and link to [`../spec/README.md`](../spec/README.md) for protocol mechanics.

| Do                                                                    | Avoid                                                                   |
| --------------------------------------------------------------------- | ----------------------------------------------------------------------- |
| "Hand work to a teammate or an agent on the same board."              | "Deterministic dispatch with revision-fenced orchestration."            |
| "When an agent needs a decision, it pauses and asks."                 | "Open a transactional Blocking Gate with run-lease fencing."            |
| "Pin the exact draft someone should review."                          | "Reference SHA-256-verified immutable Space Files payloads."            |
| Keep product previews crisp and neutral inside a warm editorial page. | Scatter rainbow badges or decorative gradients inside the Kanban board. |

## Accessibility, localization, and CSP guardrails

- Inherit all WCAG AA contrast, keyboard focus (`2px` outline, `2px` offset), `44px` hit target, RTL mirroring, and 10-locale layout rules from [`../DESIGN.md`](../DESIGN.md#accessibility-and-internationalization).
- Verify both light and dark themes (including the dark closing banner contrast) across all locales at `390px`, `1440px`, and `1920px`.
- Respect [`public/_headers`](public/_headers) and [`scripts/check-output.mjs`](scripts/check-output.mjs): zero inline scripts, zero inline `<style>` or `style=""` attributes in built HTML, zero external font/image requests, and zero telemetry in open-source builds.
