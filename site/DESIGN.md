# OwlSpace public site design system

The public site and `/app/` share one architectural visual language. Reuse the [product design system](../DESIGN.md) for typography, core colors, buttons, and UI semantics. The public site pairs editorial breathing room with flat tonal elevation, `1px` structural hairlines, and interactive product surfaces.

## Color and surfaces

[`src/styles/tokens.css`](src/styles/tokens.css) pairs the app’s Linen & Clay palette with site-specific layout tokens. Keep the main canvas paper white (`#fbf9f5`) in light mode and warm charcoal (`#1c1918`) in dark mode, with zero decorative radial glows, dot-grid masks, laser scan bars, or cross-theme dark islands. Use `--owl-accent` for primary CTAs and live status cues (`#964b33` light, `#e4a98b` dark), `--owl-surface` with `--owl-control-border` for secondary buttons, `--owl-border-strong` (`>= 3:1` contrast) for interactive control boundaries, `--site-border-hover` for decorative container hovers, and amber for human decisions. Browser chrome follows the selected theme.

- **Buttons:** `8–10px` radius; `44px` minimum height, `48px` for large actions. Reserve full pills for availability, compact switches, and metadata.
- **Hero workspace frame:** use a `1px` hairline border (`--owl-border`), `12px` radius, flat `--owl-surface` background, and a restrained contact shadow (`--site-shadow`). Inside, preserve the app's flat Card borders, status icons, and dependency cues.
- **Responsive workspace geometry:** keep every Kanban column at least `160px` wide across breakpoints. Show the `168px` sidebar, four Kanban columns, and `248px` detail inspector together at `>= 1200px`; switch navigation to persistent four-surface tabs (`Board`, `Inbox`, `#release`, `@Space`) beside the `248px` detail inspector from `1024px` to `1199px`; stack the detail inspector below horizontally scrollable `164px` columns below `1024px`.
- **Semantic metadata:** use the app's ten `data-swatch` tones: `slate`, `teal`, `blue`, `indigo`, `violet`, `pink`, `crimson`, `orange`, `amber`, and `emerald`, with explicit light and dark values. Human avatars are colored circles (`data-avatar-tone="0..6"`); Agents use rounded squares. Keep status and priority readable without color.
- **Mechanism stage & CLI workflow:** follow the active light or dark theme using flat `--owl-surface`, `--owl-sidebar`, and `--owl-canvas` steps with `1px` hairlines.

## Typography

Use `--font-display` as an alias for `--font-sans` (Geist Variable with locale-aware fallbacks); reserve Geist Mono for section indices, identifiers, or literal commands. Fonts are served locally.

- **Latin locales:** display line height `1.06`–`1.12`, headline weight `630`–`640`, and tracking `-0.035em` for the hero (`clamp(34px, 4.2vw, 56px)`) or `-0.026em` for section headings.
- **CJK locales:** prefer modern regional sans families, with zero display tracking and `1.22` line height. Preserve Korean word wrapping.
- **Arabic:** use Noto Sans Arabic Variable with zero display tracking and `1.34` line height. Mirror layout and isolate command lines, filenames, handles, prices, and other left-to-right runs with `<bdi>`.

## Page composition

1. **Live workspace:** lead with Cloud-first open-core positioning—opening OwlSpace Cloud as the primary action and open-source GitHub self-hosting as the secondary path—while preserving neutral Cloud assembly anchors. Follow Northstar's v2.4 onboarding release through Agent pickup, a decision in Maya's Inbox, a linked conversation cue inside the card inspector, and the feedback handoff that unlocks Nora's release-notes Card. Below the board, present eight core agent runtimes inline with a native `<details>` disclosure for eight additional runtimes.
2. **Mechanism (`#mechanism`):** show how a Ready Card wakes an Agent and a mention steers it, how Instructions, Memory, Skills, Space Files, and Connectors become available, how a decision pauses work for a human while prerequisites unlock waiting Cards, and how scheduled check-ins pair with Loop Guard.
3. **Daily collaboration (`#capabilities`):** present Saved Views, the `#release` Channel with `@Builder` follow-through, and a four-category grouped Inbox (`Needs action`, `Mention`, `Update`, `System`) on the open canvas with hairline dividers, linking to the same `#21` Card from the Channel and Inbox.
4. **Hosting (`#deploy`):** present the flat three-spoke execution boundary diagram, static three-step CLI connection workflow with supported platforms, license labels, and four trust indicators, and the OwlSpace Cloud / open-source self-host split (PostgreSQL 17 plus a local volume or S3-compatible storage).
5. **FAQ (`#faq`):** present concise answers in a sticky-heading hairline accordion directly on the canvas.
6. **Closing ledger & multi-column footer:** close with a theme-adaptive two-column architectural action band and a five-zone SaaS footer (Brand & community, Product, Guides & agents, Open source, Company & legal with verified `hello@owlspace.app` and `support@owlspace.app` contacts).

## Interactive motion

- **Hero:** the reducer is shared by autoplay and visitor actions. Play through the three beats and show elapsed progress. On takeover, pause without moving or resetting Cards. FLIP captures pre-commit rectangles and WAAPI lifts each moving Card through a three-keyframe arc (`480ms`, `cubic-bezier(0.22, 1, 0.36, 1)`). Selecting the linked conversation cue in the detail inspector opens the corresponding `#release` Channel, `@Space` DM, or `Inbox` view.
- **Mechanism:** let visitors choose any step or pause playback. The `4.8s` progress clock only runs while the stage is in view, the document is visible, and the stage is neither hovered nor focused.
- **Saved Views & Inbox:** cycle Saved Views gently when in view (pausing on hover, focus, or selection) with staggered card transitions; keep the `#21` fragment target present in every view. Allow toggling items in the four-category Inbox preview with live counter feedback.
- **Entry:** reserve one-shot `18px` rise-and-fade reveals for below-the-fold content. The hero paints immediately. Reduced motion disables autoplay, reveal offsets, and movement; manual controls remain usable.

## Accessibility, localization, and delivery

Use visible keyboard focus and verify contrast, long labels, and mixed-direction text. Review both themes across locales at `390px`, `1024px`, `1200px`, and `1440px`. Write about what a team can do, using the [product glossary](src/i18n/GLOSSARY.md) for consistent terminology.

Use classes, `data-*` attributes, external modules, and WAAPI to meet the [same-origin CSP](public/_headers). Built pages contain no inline executable scripts, stylesheets, style attributes, or event handlers. JSON-LD remains inert metadata. Open-source builds serve assets locally, contain no hardcoded commercial pricing tiers, and include no telemetry.
