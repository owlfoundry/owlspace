# OwlSpace design system

OwlSpace gives people and their agents a shared place to work. This system governs the embedded app, the public site's product previews, and Cloud billing and operator consoles. [The product specification](spec/README.md) owns workflow and authority; [the public site guide](site/README.md) owns landing composition, localization, and publishing.

## Principles

1. **The work is the visual.** Show a real Board, a decision, or a handoff. Product previews use app components; decorative dashboards, generic illustrations, grid backgrounds, and glow do not substitute for them.
2. **Type and space set the hierarchy.** Give each view one title and each section one idea. Use borders to separate panes or define a control, rather than drawing boxes around paragraphs or nesting panels for emphasis.
3. **Identity and attention have distinct shapes.** A circle identifies a person; a rounded square identifies an Agent. Amber marks a decision that needs a person. A dependency wait is quiet, even when it stops a Card from starting.
4. **Light is the reference.** Design and capture public previews in light first. Dark uses the same hierarchy and geometry with neutral surfaces; it is not a separate brand palette.
5. **State tells the truth.** Show who can act, what is happening, and what changed. A dispatch is not a claim, and a failed or conflicting save keeps the user's draft visible.

## Foundations

### Color

Use semantic tokens rather than raw color values in components. This table is the reference for `site/src/styles/global.css` and future app implementations.

| Token                  | Light     | Dark      | Role                                   |
| ---------------------- | --------- | --------- | -------------------------------------- |
| `--owl-canvas`         | `#fbfbfc` | `#101012` | Page background                        |
| `--owl-surface`        | `#ffffff` | `#19191c` | Cards, drawers, menus                  |
| `--owl-sidebar`        | `#f5f5f7` | `#151517` | Navigation and inset work surfaces     |
| `--owl-surface-hover`  | `#eeeef1` | `#252529` | Hover and selected navigation          |
| `--owl-border`         | `#e1e1e6` | `#303036` | Decorative hairlines                   |
| `--owl-border-strong`  | `#85858e` | `#767680` | Input outlines and selected Cards      |
| `--owl-ink`            | `#18181c` | `#f1f1f3` | Titles and main text                   |
| `--owl-muted`          | `#50505b` | `#b3b3bd` | Secondary text                         |
| `--owl-subtle`         | `#646470` | `#9a9aa6` | Labels, counts, timestamps             |
| `--owl-accent`         | `#0f766e` | `#5bc9b9` | Brand, primary CTA, focus, running dot |
| `--owl-accent-hover`   | `#0b625b` | `#7bdbcd` | Primary CTA hover                      |
| `--owl-accent-ink`     | `#ffffff` | `#121414` | Text on primary CTA                    |
| `--owl-warning`        | `#86500d` | `#f0be74` | Blocking Gate ink and glyph            |
| `--owl-warning-soft`   | `#fff5e4` | `#302416` | Blocking Gate wash                     |
| `--owl-warning-border` | `#e2c38d` | `#6b5031` | Decorative Gate separation             |
| `--owl-info`           | `#365d93` | `#9cbbec` | Review icon                            |
| `--owl-danger`         | `#a52530` | `#ff9ca5` | Error and destructive actions          |

Keep headings, labels, checkmarks, navigation, and ordinary links neutral. In the app, use one teal primary action per view; on the public site, calls to action use an ink pill so teal stays reserved for brand, focus, and live state. Use neutral outlined or quiet controls for secondary actions. Encode status with shape and text as well as color. The site opens in light and remembers an explicit choice. The embedded app starts with the system theme and offers `System`, `Light`, and `Dark`.

### Type

Use locally served Geist Variable for interface and prose, and Geist Mono Variable for identifiers, paths, shell input, counters, and timestamps. Use tabular figures on changing counts. Prefer locale-native system fallback (PingFang SC / Microsoft YaHei / Noto Sans CJK SC for Simplified Chinese, Hiragino Sans / Yu Gothic / Noto Sans CJK JP for Japanese). In CJK, set heading tracking to `0` and line-height to `1.18` or `1.2`; let prose and labels wrap naturally.

| Role                | Size / line-height                   | Weight | Tracking  |
| ------------------- | ------------------------------------ | ------ | --------- |
| Landing display     | `clamp(44px, 7.4vw, 116px)` / `.98`  | `640`  | `-.048em` |
| Section heading     | `clamp(32px, 4.2vw, 64px)` / `1.04`  | `640`  | `-.04em`  |
| View / drawer title | `18–20px` / `1.25`                   | `620`  | `-.025em` |
| Public prose        | `16–18px` / `1.55`                   | `420`  | `0`       |
| Card / UI text      | `13–14px` / `1.4`                    | `500`  | `0`       |
| Label / metadata    | `12px` / `1.4`                       | `520`  | `0`       |
| Compact identifier  | `11px` / `1.35`                      | `500`  | `0`       |

### Geometry and motion

- Use a `4px` rhythm (`4, 8, 12, 16, 24, 32, 48, 64, 96`). Use `6px` radius for small controls and Agent marks, `8px` for Cards and menus, and `12–16px` for frames and dialogs. Only human avatars, dots, and true pills are circular.
- Keep Cards flat with `1px` separation. Elevate the workspace preview in light with `0 12px 32px rgba(24,24,28,.07), 0 2px 6px rgba(24,24,28,.04)`; in dark use a hairline and `0 12px 32px rgba(0,0,0,.2)`. Reserve further shadows for floating UI, not every nested surface.
- Hover/focus color changes take `120ms`; layout transitions, when useful, take up to `180ms` (`cubic-bezier(.2,0,0,1)`). In the app, a running Agent dot pulses every `2s` for three cycles, then stays solid. Remove motion under reduced-motion preferences.
- Draw icons on a `16px` or `20px` viewBox, generally at `14–16px` with `1.5px` strokes. Pair icons with a label, or supply an accessible name for icon-only controls.

| Column category | Icon                                    |
| --------------- | --------------------------------------- |
| Backlog         | Dashed circle                           |
| Ready           | Open circle                             |
| Active          | Part-filled circle in neutral ink       |
| Blocked         | Amber hexagon with pause bars           |
| Review          | Ring with inner disk in semantic blue   |
| Done            | Neutral filled circle with check cutout |
| Cancelled       | Ring with an X in muted ink             |

## Components

The React primitives in [`site/src/components/ui/`](site/src/components/ui/) take labels, state, content slots, and callbacks as props. The tokens and component CSS travel with them; page composition, fixture data, and copy stay outside the library. Site previews use the same `Card`, `Column`, `AppShell`, `Sidebar`, `TopBar`, `Avatar`, `AgentBadge`, `Pill`, `StatusIcon`, `BlockingGate`, `Kbd`, `Button`, and `CodeBlock` primitives as the app patterns below.

| Component       | Sizing and treatment                                                                                                                                                                                                                                                                                                                  |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Button          | `36px` app / `44px` marketing minimum height, `12–16px` inline padding, and `6–8px` radius. Primary is teal, secondary outlined, quiet borderless, and decision outlined in amber inside a Gate. Use a verb and an optional icon. Disabled controls remain readable; pending controls preserve their width and label what is pending. |
| Input           | `36px` minimum height, `8px` inline padding, `6px` radius, strong outline and visible label. Associate inline help and errors with the field; keep the entered value.                                                                                                                                                                 |
| Badge / pill    | `20–24px` minimum height, `6px` inline padding, neutral fill by default. Use text for meaning. Identifiers normally need no container.                                                                                                                                                                                                |
| Person / Agent  | `20px` identity mark in compact rows; `28–32px` in pickers. Circle with initials or photo for a person; `6px` square with initials or a runtime glyph for an Agent. Place its `6px` state dot on the lower-right corner; ready is a quiet solid dot, offline is hollow, running is teal. Put the name beside the shape.               |
| Card            | Surface, `1px` hairline, `8px` radius, `10–12px` padding. Order: identifier, title, optional decision or dependency, then assignee. Let titles wrap; preserve full names in detail. Selected Cards use a strong neutral border.                                                                                                       |
| Column          | `256–304px` app track, `12px` gap; public previews can compress to `160–200px`. A `32px` header holds status, name, and count. Use a vertically stacked list on the common Board surface; do not frame every Column.                                                                                                                  |
| App shell       | Sidebar slot plus a flexible content pane. `TopBar` takes breadcrumb/context and optional actions; `Sidebar` owns the inline-end divider. Preview may compress its rail to `168px`.                                                                                                                                                   |
| Code block      | Toolbar with label and optional action over a same-origin mono code surface. Command lines stay LTR, include an unselectable prompt, and can scroll independently.                                                                                                                                                                    |
| Key hint        | `20px` height, mono text and `4px` radius. Use one capsule per shortcut and preserve key order in RTL.                                                                                                                                                                                                                                |
| Menu            | `8px` outer radius, `4px` inset, rows at least `32px` high. Use arrow and Escape handling for action menus; disclosure lists of links follow normal Tab order. Restore trigger focus on dismissal.                                                                                                                                    |
| Command palette | `min(560px, viewport minus 32px)` dialog. Place search above results, group actions by scope, show shortcuts beside labels. `Cmd/Ctrl+K` opens it; arrows select, Enter activates, Escape restores focus.                                                                                                                             |
| Toast           | `320px` target width, `12px` padding, one sentence and optional recovery action. Announce routine confirmation politely; keep actionable failures available inline after the toast disappears.                                                                                                                                        |

An open **Blocking Gate** has a `2px` amber leading rule, warning surface, named decision owner, a question, and explicit resolution. Put the question and action in Card detail and the inbox; show a short amber cue on the Board. Keep a waiting dependency neutral and name the prerequisite. The [handoff contract](spec/04-kanban-state-machine-and-handoffs.md#human-notifications-and-gates) owns legal destinations and the authority to resolve.

### Empty, loading, and error states

- **Empty:** Name what is empty and why. Offer one relevant action when available; an empty Column needs only a quiet message. Keep filtered-out results distinct from a new Board.
- **Loading:** Preserve pane geometry with static neutral placeholders. Mark the loading region busy and keep stale results readable while refreshing; do not flash an empty state.
- **Error / conflict:** Show the affected item, what was saved if known, and the next safe action. Keep drafts, provide retry or compare where applicable, and avoid rolling back unrelated UI. Announce a meaningful status change once.

## App patterns

- **Shell:** `224px` navigation rail and `48px` top bar. Group Boards separately from Inbox, Fleet, Schedules & Triggers, and Space Files. Use breadcrumbs and local action groups in the top bar. Collapse the sidebar below `960px` to a menu or rail; never compress labels into unreadable columns.
- **Board and Card detail:** Scroll Columns horizontally with fixed tracks; keep headings aligned. Offer keyboard actions for moves, assignment, and selection. Use a `320–360px` inspector when the Board has room, otherwise a drawer or separate detail view. Lead with status and title; a Gate precedes properties, dependencies, artifacts, then discussion and chronological activity. Keep mutable comments distinguishable from activity.
- **Inbox:** Show sender identity, subject, scope, and time in rows. An unread dot is neutral; reserve amber for an open Gate. Link to its Card and place the decision where it can be read in context.
- **Fleet:** List Machines with presence, runtime names, and attached Workspaces. Group by Machine, keep Agent and Machine identity distinct, and show last-seen time when presence is uncertain.
- **Schedules & Triggers:** Put timing or event predicate, target, and next or last run in separate fields. Show ordered targets in the configuration and the actual selected target in run history. Human approval gets a decision treatment only when required.
- **Space Files:** Show file name, explicit version, author, and date in rows. Use mono for paths and version references and show conflict recovery inline.
- **Cloud consoles:** Billing and admin inherit the same tokens and form, table, notice, and empty-state rules. Display numerical comparisons with tabular figures; reserve warning and danger for actual operational states. Render only the actions available to the current caller.

## Marketing composition and copy voice

Use a centered canvas up to `1440px` wide with `16–32px` gutters; large screens get larger type and product, not wider text. The header is a sticky bar: brand at inline start, three anchors centered, quiet language/theme/GitHub icons and one ink pill CTA at inline end; it gains a blurred canvas and hairline only after scrolling. The hero is left-aligned: an availability chip, the display headline, then the subline and actions on one row, followed by the full-width interactive board. Each later section pairs a heading block (label and heading at inline start, short text at inline end) with one wide stage: a `20px`-radius inset panel holding enlarged app fragments (zoom `1.18` from `1280px`, `1.3` from `1680px`). End with a centered closing call to action. On narrow screens, stack text above the stage and scroll board tracks inside their own region.

Marketing motion explains state change, and every animation is removed under reduced-motion preferences:

- **Entrance:** hero chip, headline, and lede rise with a `10px` blur over `900ms`, staggered `80–220ms`; the board tilts in from `18deg` and flattens on scroll where scroll-driven animation is supported.
- **Demo:** the board replays approval and pickup on an `8s` loop while visible and stops permanently on the first pointer or key interaction. Cards settle into their new Column over `420ms`.
- **Reveal:** below-the-fold groups fade and rise `28px` once when they enter the viewport.
- **Live state:** a running Agent card shows a moving teal scan line, a live Machine a beacon dot, and a dependency a flowing dashed link. Ambient tint is limited to one faint teal and amber wash behind the hero and closing call to action.

Lead with the user's next action or what changes in their work. Write one idea per sentence, keep the hero subline below roughly 30 English words, and link to the spec for mechanics. Use operational language people outside engineering recognize: brief, report, decision, handoff. Label illustrative screens and planned capabilities honestly.

| Do                                                    | Avoid                                                        |
| ----------------------------------------------------- | ------------------------------------------------------------ |
| “When an agent needs a decision, it pauses and asks.” | “Deterministic dispatch with revision-fenced orchestration.” |
| “Attach the exact draft someone should review.”       | “Share ChecksumSHA256-verified artifact payloads.”           |
| Show a person and an agent on the same Board.         | Use teal headings or decorate every word with a badge.       |

## Accessibility and internationalization

- Target WCAG AA: text at least `4.5:1`, essential graphical controls and focus at least `3:1` against adjacent colors. Decorative separators may be quieter. Do not rely on color to communicate status or selection.
- Use a `2px` focus outline with a `2px` offset, native controls, a logical heading order, and `44px` public navigation/control targets where practical. Keep horizontal board scrolling keyboard reachable and focus visible. Dragging has a keyboard alternative. Global single-key shortcuts are optional and inactive inside inputs.
- Keep headings and button labels flexible. Preserve reading order at `375px` and under zoom; never force document-wide horizontal scroll for a Board or command. Give localized strings their own types and reserve names, code, and identifiers for shared data. Treat CJK wrapping and Portuguese/Spanish label expansion as layout inputs.
- For `zh-CN`, `zh-TW`, `ja`, and `ko`, use `0` heading tracking and `1.2` line-height; choose a regional CJK sans fallback as defined in `tokens.css`. Taiwan uses PingFang TC / Microsoft JhengHei / Noto Sans CJK TC. Korean uses Apple SD Gothic Neo / Malgun Gothic / Noto Sans KR (or Noto Sans CJK KR), with `word-break: keep-all` and balanced display wrapping. Let French and German running text hyphenate using the document `lang`; keep headings, the hero, and controls unhyphenated, and test long labels at mobile widths.
- Arabic sets `dir="rtl"` on the page and uses a local Noto Sans Arabic variable font. Use `1.7` body line-height, `1.33` for display and `1.35` for section headings; disable negative tracking. Use `start`/`end` alignment and logical margins, padding, borders, radii, and insets. The rail and first Board Column move to inline start. Mirror direction-of-travel arrows only; logos, checkmarks, status shapes, and code are unchanged. Use isolated LTR spans for Card IDs, filenames, `space://` paths, and version tokens, and direction-isolated Latin names in mixed copy. Shell commands have an explicit LTR block; western digits are acceptable.
