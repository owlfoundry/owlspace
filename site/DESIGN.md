# OwlSpace public site design system

The public site and `/app/` should feel like the same OwlSpace. Share the [product design system](../DESIGN.md) for typography, core colors, buttons, and UI semantics. The public site adds a larger display scale, more breathing room, and motion that explains what the product does.

## Color and surfaces

[`src/styles/tokens.css`](src/styles/tokens.css) pairs the app’s Linen & Clay palette with site-specific layout tokens. Keep the main canvas paper white (`#fbf9f5`) or warm charcoal (`#1c1918`). Use `--owl-accent` for primary CTAs and small live cues (`#964b33` light, `#e4a98b` dark), `--owl-surface` with `--owl-control-border` for secondary buttons, and amber for a human decision. Use linen for the primary CTA on the dark closing banner. Browser chrome follows the selected theme.

- **Buttons:** `8–10px` radius; `44px` minimum height, `48px` for large actions. Reserve full pills for availability, compact switches, and metadata.
- **Hero frame:** use a crisp border, subtle elevation, and a restrained clay and apricot ambient wash behind the workspace. Inside, keep the app's flat Card borders, status icons, and quiet dependency cues.
- **Semantic metadata:** use the app's ten `data-swatch` tones: `slate`, `teal`, `blue`, `indigo`, `violet`, `pink`, `crimson`, `orange`, `amber`, and `emerald`. Match the local surface with explicit light and dark values, including `.dark-stage` under a light page theme. Human avatars are colored circles (`data-avatar-tone="0..6"`); Agents use rounded squares. Keep status and priority readable without color.
- **Mechanism theater:** use the native dark surface family in both page themes, with a restrained clay glow and a persistent stage for the four scenes.

## Typography

Use `--font-display` as an alias for `--font-sans` (Geist Variable with locale-aware fallbacks); reserve Geist Mono for identifiers or literal commands. Fonts are served locally.

- **Latin locales:** display line height `1.08`, headline weight `650` (smaller headings `630–640`), and tracking `-0.036em` for the hero or `-0.026em` for smaller headings.
- **CJK locales:** prefer modern regional sans families, with zero display tracking and `1.2` line height. Preserve Korean word wrapping.
- **Arabic:** use Noto Sans Arabic Variable with zero display tracking and `1.34` line height. Mirror layout and isolate command lines, filenames, handles, and other left-to-right runs.

## Page composition

1. **Live workspace:** lead with OwlSpace Cloud availability and “See how it works,” with GitHub as a secondary path. Follow Northstar's v2.4 onboarding release through Agent pickup, an approval in Maya's Inbox, and the feedback handoff that unlocks Nora's release-notes Card. The runtime strip identifies the agents teams already use.
2. **Mechanism (`#mechanism`):** show how a Ready Card wakes an Agent and a mention steers it, how Instructions, Memory, Skills, Space Files, and Connectors become available, and how a Blocking Gate pauses work for a human. Show how completing a prerequisite makes a waiting Ready Card eligible to start. Close with `@Space` schedules and Loop Guard pausing automatic wakeups when a loop gets out of hand.
3. **Daily collaboration (`#capabilities`):** present Saved Views, the `#release` Channel, and an interactive grouped Inbox directly on the open canvas with hairline dividers rather than nested outer boxes. Show Milestone v2.4, sub-card progress, and configurable archiving as product UI, linking to the same `#21` Card from the Channel and Inbox.
4. **Hosting (`#deploy`):** keep the execution map, CLI terminal connection row with single-row trust indicators, and symmetrical OwlSpace Cloud / open-source self-host split flowing directly on the open canvas with hairline dividers and GitHub links. Keep protocol details in the specification, linked from self-host and the footer.
5. **FAQ (`#faq`):** present concise answers in a sticky-heading hairline accordion directly on the canvas so visitors can scan questions without boxed card clutter.

## Interactive motion

- **Hero:** the reducer is shared by autoplay and visitor actions. Play through the three beats and show elapsed progress. On takeover, pause without moving or resetting Cards. FLIP captures pre-commit rectangles and WAAPI lifts each moving Card through a three-keyframe arc (`480ms`, `cubic-bezier(0.22, 1, 0.36, 1)`). CSS handles Agent activity, decision pulses, and the dependency unlock highlight.
- **Mechanism:** let visitors choose any step or pause playback. The `4.8s` progress clock only runs while the stage is in view, the document is visible, and the stage is neither hovered nor focused. Keep the chosen step visible on pause. Context items enter with a small stagger, and the stage ambient glow shifts subtly with the active scene.
- **Saved Views & Inbox:** cycle Saved Views gently when in view (pausing on hover, focus, or selection) with staggered card transitions so changing views feels like filtering one board; keep the `#21` fragment target present in every view. Allow toggling items in the Inbox preview with live counter feedback.
- **Entry & Architecture:** reserve one-shot `18px` rise-and-fade reveals for below-the-fold content. The hero paints immediately. Keep execution-map signal pulses flowing smoothly while in view with endpoint hover highlights, and animate the CLI connection trace on entry. Reduced motion disables autoplay, reveal offsets, and movement; manual controls remain usable.

## Accessibility, localization, and delivery

Use visible keyboard focus and verify contrast, long labels, and mixed-direction text. Review both themes across all ten locales at `390px`, `1440px`, and `1920px`. Write about what a team can do, using the [product glossary](src/i18n/GLOSSARY.md) for consistent terminology.

Use classes, `data-*` attributes, external modules, and WAAPI to meet the [same-origin CSP](public/_headers). Built pages contain no inline executable scripts, stylesheets, style attributes, or event handlers. JSON-LD remains inert metadata. Open-source builds serve assets locally and include no telemetry.
