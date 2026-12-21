# OwlSpace design system

OwlSpace gives people and their agents a shared place to work. This system governs the embedded app, Cloud billing and operator consoles, and the shared product UI primitives embedded inside public previews. [The public site design system](site/DESIGN.md) owns the marketing website's visual language, editorial typography, layout rhythm, and interactive showcase motion; [the product specification](spec/README.md) owns workflow and authority; [the public site guide](site/README.md) owns localization and publishing.

## Principles

1. **The work is the visual.** Show a real Board, a decision, or a handoff. Product previews use app components; decorative dashboards, generic illustrations, grid backgrounds, and glow do not substitute for them.
2. **Type and space set the hierarchy.** Give each view one title and each section one idea. Use borders to separate panes or define a control, rather than drawing boxes around paragraphs or nesting panels for emphasis.
3. **Identity and attention have distinct shapes.** A circle identifies a person; a rounded square identifies an Agent. Amber marks a decision that needs a person. A dependency wait is quiet, even when it stops a Card from starting.
4. **Light is the reference.** Design and capture public previews in light first. Dark uses the same hierarchy and geometry with warm charcoal surfaces and apricot accents.
5. **State tells the truth.** Show who can act, what is happening, and what changed. A dispatch is not a claim, and a failed or conflicting save keeps the user's draft visible.

## Foundations

### Color

Linen & Clay pairs paper-white work surfaces and a light linen rail with cocoa text, clay actions, and a pale apricot selection. The [Dual-Wing Owl mark](site/README.md#brand-assets) uses linen `#efe5d1`, cocoa `#39322f`, and clay `#ae6043`. Use semantic tokens in components. The [embedded app tokens](crates/owlspace-server/web/src/styles/tokens.css) own the product roles; site previews use the same palette.

| Token                    | Light     | Dark      | Role                                   |
| ------------------------ | --------- | --------- | -------------------------------------- |
| `--owl-canvas`           | `#fbf9f5` | `#1c1918` | Standalone pages and Board canvas      |
| `--owl-shell`            | `#f4eee4` | `#191716` | Work and Settings outer shell and rail |
| `--owl-surface`          | `#fffdf9` | `#231f1d` | Inset sheet, drawers, and menus        |
| `--owl-card`             | `#ffffff` | `#2d2825` | Raised paper face for Board Cards      |
| `--owl-surface-subtle`   | `#f8f3ec` | `#2b2623` | Grouped forms and preferences          |
| `--owl-sidebar`          | `#f3ece1` | `#211d1b` | Neutral insets and marks               |
| `--owl-surface-hover`    | `#f1e9df` | `#322b27` | Quiet hover feedback                   |
| `--owl-surface-selected` | `#f1dfd2` | `#412f27` | Selected navigation and controls       |
| `--owl-border`           | `#e5dbd0` | `#3b322d` | Decorative hairlines                   |
| `--owl-border-strong`    | `#8f7e71` | `#917e71` | Input outlines and selected Cards      |
| `--owl-ink`              | `#39322f` | `#f3eae2` | Titles and main text                   |
| `--owl-muted`            | `#5d514a` | `#c6b7ab` | Secondary text                         |
| `--owl-subtle`           | `#6b5d52` | `#b8a89b` | Labels, counts, timestamps             |
| `--owl-accent`           | `#964b33` | `#e4a98b` | Primary action, focus, and live cues   |
| `--owl-accent-hover`     | `#7f3c27` | `#efbda3` | Primary CTA hover                      |
| `--owl-accent-ink`       | `#fffdf9` | `#251b16` | Text on primary CTA                    |
| `--owl-warning`          | `#86500d` | `#f0be74` | Blocking Gate ink and glyph            |
| `--owl-warning-soft`     | `#fff5e4` | `#302416` | Blocking Gate wash                     |
| `--owl-warning-border`   | `#e2c38d` | `#6b5031` | Decorative Gate separation             |
| `--owl-info`             | `#365d93` | `#9cbbec` | Review icon                            |
| `--owl-danger`           | `#a52530` | `#ff9ca5` | Error and destructive actions          |

Keep headings, labels, checkmarks, navigation, and ordinary links neutral. Use one clay or apricot primary action per view. The light CTA uses deeper clay than the artwork to keep its label readable. Reserve amber for decisions, green for success, and crimson for danger. Keep user label and avatar swatches independent of brand treatment. Use neutral outlined or quiet controls for secondary actions. Encode status with shape and text as well as color. The site opens in light and remembers an explicit choice. The embedded app starts with the system theme and offers `System`, `Light`, and `Dark`.

### Type

Use locally served Geist Variable for interface and prose, and Geist Mono Variable for identifiers, paths, shell input, counters, and timestamps. Use tabular figures on changing counts. Prefer locale-native system fallback (PingFang SC / Microsoft YaHei / Noto Sans CJK SC for Simplified Chinese, Hiragino Sans / Yu Gothic / Noto Sans CJK JP for Japanese). In CJK, set heading tracking to `0` and line-height to `1.18` or `1.2`; let prose and labels wrap naturally.

| Role                | Size / line-height | Weight | Tracking  |
| ------------------- | ------------------ | ------ | --------- |
| View / drawer title | `18–20px` / `1.25` | `620`  | `-.025em` |
| Body / UI prose     | `14–16px` / `1.5`  | `420`  | `0`       |
| Card / UI text      | `13–14px` / `1.4`  | `500`  | `0`       |
| Label / metadata    | `12px` / `1.4`     | `520`  | `0`       |
| Compact identifier  | `11px` / `1.35`    | `500`  | `0`       |

Display headings and editorial typography for the marketing site are defined in [`site/DESIGN.md`](site/DESIGN.md#typography).

### Geometry and motion

- Use a `4px` rhythm (`4, 8, 12, 16, 24, 32, 48, 64, 96`). Use `6px` radius for small controls and Agent marks, `8px` for Cards and menus, and `12–16px` for frames and dialogs. Only human avatars, dots, and true pills are circular.
- Keep Cards flat with `1px` separation. Elevate the workspace preview in light with `0 12px 32px rgba(57,50,47,.07), 0 2px 6px rgba(57,50,47,.04)`; in dark use a hairline and `0 12px 32px rgba(0,0,0,.2)`. Reserve further shadows for floating UI, not every nested surface.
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

| Component       | Sizing and treatment                                                                                                                                                                                                                                                                                                                                   |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Button          | `36px` app / `44px` marketing minimum height, `12–16px` inline padding, and `6–8px` radius. Primary follows the theme accent, secondary outlined, quiet borderless, and decision outlined in amber inside a Gate. Use a verb and an optional icon. Disabled controls remain readable; pending controls preserve their width and label what is pending. |
| Input           | `36px` minimum height, `8px` inline padding, `6px` radius, strong outline and visible label. Associate inline help and errors with the field; keep the entered value.                                                                                                                                                                                  |
| Badge / pill    | `20–24px` minimum height, `6px` inline padding, neutral fill by default. Use text for meaning. Identifiers normally need no container.                                                                                                                                                                                                                 |
| Person / Agent  | `20px` identity mark in compact rows; `28–32px` in pickers. Circle with initials or photo for a person; `6px` square with initials or a runtime glyph for an Agent. Place its `6px` state dot on the lower-right corner; ready is a quiet solid dot, offline is hollow, running uses the theme accent. Put the name beside the shape.                  |
| Card            | Surface, `1px` hairline, `8px` radius, `10–12px` padding. Order: identifier, title, optional decision or dependency, then assignee. Let titles wrap; preserve full names in detail. Selected Cards use a strong neutral border. Use a slightly brighter Card face than the Board canvas in both themes.                                                |
| Column          | `256–304px` app track, `12px` gap; public previews can compress to `160–200px`. A `32px` header holds status, name, and count. Use a vertically stacked list on the common Board surface; do not frame every Column.                                                                                                                                   |
| App shell       | One rail and one inset sheet for Work and Settings. The rail owns scope and navigation; the shared `48px` header owns the view title and its actions. Site previews may compress the rail to `168px`.                                                                                                                                                  |
| Code block      | Toolbar with label and optional action over a same-origin mono code surface. Command lines stay LTR, include an unselectable prompt, and can scroll independently.                                                                                                                                                                                     |
| Key hint        | `20px` height, mono text and `4px` radius. Use one capsule per shortcut and preserve key order in RTL.                                                                                                                                                                                                                                                 |
| Menu            | `8px` outer radius, `4px` inset, rows at least `32px` high. Use arrow and Escape handling for action menus; disclosure lists of links follow normal Tab order. Restore trigger focus on dismissal.                                                                                                                                                     |
| Command palette | `min(560px, viewport minus 32px)` dialog. Place search above results, group actions by scope, show shortcuts beside labels. `Cmd/Ctrl+K` opens it; arrows select, Enter activates, Escape restores focus.                                                                                                                                              |
| Toast           | `320px` target width, `12px` padding, one sentence and optional recovery action. Announce routine confirmation politely; keep actionable failures available inline after the toast disappears.                                                                                                                                                         |

An open **Blocking Gate** has a `2px` amber leading rule, warning surface, named decision owner, a question, and explicit resolution. Put the question and action in Card detail and the inbox; show a short amber cue on the Board. Keep a waiting dependency neutral and name the prerequisite. The [handoff contract](spec/04-kanban-state-machine-and-handoffs.md#notifications-and-blocking-gates) owns legal destinations and the authority to resolve.

### Filter controls

- Use a `32px` compact scale for toolbar inputs, pickers, and buttons: `13px` type, `6px` radius, and a `1px` hairline on outlined controls. Keep standard form controls at `36px` and align adjacent controls on the same centerline.
- Keep segmented switchers in one horizontally scrollable row. Use `26px` items in a `32px` frame, or `32px` outlined chips for an icon-and-name filter. Keep labels intact and focused items visible as the strip scrolls.
- Use `FilterBar` for saved views, search, and additional filters. From `640px`, keep them on one row with secondary navigation at the trailing edge. Below `640px`, put Search and Filters on the first row and divide the second row equally between the saved view and secondary navigation when both are present. Use equal-width tracks for expanded filter fields and keep applied filters on one scrollable line with a visible clear action.

### Page archetypes

| Layout         | Use                                                                                                                                                                                                                                                      |
| -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `CanvasPage`   | Full-bleed Board and discussion surfaces. The canvas or timeline owns its scrolling; `WorkBar` supplies shell actions. Discussions center a shared content rail within the available panel.                                                              |
| `ListPage`     | Full-width, start-aligned lists with shared gutters. Each row uses a `52px` minimum height, `10px` block padding, `12px` gaps, and a separating hairline. Tint the whole row on hover and focus-within; align actions and metadata toward the end.       |
| `SettingsPage` | A single-purpose preferences page centers a single rail (about `800px`). Stack related rows with shared label and control edges, a subtle fill, and separating hairlines. On mixed pages, align forms to the shared gutter and let lists span the sheet. |
| `AuthFrame`    | Centered sign-in and onboarding, outside the workspace shell.                                                                                                                                                                                            |

The PWA imports domain styles from `src/styles/surfaces/`. Shared primitives own their controls' borders, radii, and interaction states. Feature CSS styles layout and explicit feature classes; it never restyles shared Button, ActionMenu, Dialog, or Combobox internals through a broad descendant selector.

### Empty, loading, and error states

- **Empty:** Use `EmptyState` with one of three variants. `page` centers a meaningful title, optional detail, and a relevant action. A small illustration can replace the icon to show what belongs here. When setup takes two steps, pair a single action with two illustrated instructions, stacked on narrow screens. Keep the meaning in the text. Animate a teaching cue once and show its final frame under reduced motion. `section` keeps a compact, icon-free message inside a card or panel. `filtered` shows a compact zero-match message and a clear-filters action. An empty Column needs only a quiet message.
- **Loading:** Preserve pane geometry with static neutral placeholders. Mark the loading region busy and keep stale results readable while refreshing; do not flash an empty state.
- **Error / conflict:** Show the affected item, what was saved if known, and the next safe action. Keep drafts, provide retry or compare where applicable, and avoid rolling back unrelated UI. Announce a meaningful status change once.

## App patterns

- **Shell:** At `960px` and above, the `224px` rail and shell share a background without a dividing line. The sheet has an `8px` inset, a `1px` decorative border, and a `12px` radius. A `24px` gutter aligns the title, list, and form groups at `257px` from the viewport's inline start. The shared `48px` header holds one title. Connection, deployment, and read-only notices occupy their own row, followed by the scrollable view. In Work, collapsing the rail moves Search and the reopen control to the bar's trailing end.
- **Settings shell:** Desktop Back, Search, and scope identity live in the rail. The header shows one page title and at most one primary action; detail and role text stay in the body. Below `960px`, both shells are full bleed with `16px` gutters, compact scope context, and one drawer trigger in the shared bar. The drawer contains navigation, Back where applicable, and Search. It opens at inline start and supports an outward swipe, Escape, and a close button.
- **Profile:** Lead with the signed-in identity and its edit action. Stack preferences, security, and app/storage groups within the same rail. Keep secondary details in rows, avoid repeating a heading as a row label, and keep controls on the trailing edge where the viewport allows. Parallel setup choices, such as Local machines and Cloud connections, can sit side by side.
- **Channel and DM timelines:** Center message rows, date dividers, and the composer on one elastic rail up to `1120px` inside the available panel. On narrower panels, use the full available width inside the shell gutters. Cap prose separately (about `72ch`, or `44ic` for Chinese and Japanese). Scroll history independently of the composer and keep fenced code horizontally scrollable within its block.
- **Channel and DM editing:** Use a light formatting strip, an independent self-growing text row, and a bottom action bar inside one outlined container. Group Markdown tools with hairlines. Keep attachments, `Aa`, and available mentions at the start of the action bar; put Send at the end. Open the strip by default on desktop; collapse it on phones and short windows. Reveal attachment chips on demand. Name and title icon-only controls; keep `44px` targets on coarse pointers. The editor stores Markdown text, and messages render it with literal line breaks in prose. `Cmd/Ctrl+B` and `Cmd/Ctrl+I` edit the selection; `Enter` sends from the composer, `Shift+Enter` adds a line, and IME confirmation never sends.
- **Window chrome:** Work and Settings keep one page title. With a native Window Controls Overlay, wide macOS windows integrate history controls into the rail or collapsed Work header. Other overlay windows get one draggable row for the rail toggle and history. Keep OS caption insets physical, page alignment logical, and Back/Forward subject to the existing navigation guard.
- **Touch and viewport:** Coarse-pointer controls use `44px` targets and editable text uses at least `16px`. Fine-pointer controls remain compact in narrow windows. Boards and chip strips keep their horizontal scrolling. On narrow touch devices at normal zoom, size the shell and top-layer surfaces to the visual viewport. Each outer surface owns its safe-area insets; suppress the bottom inset when a focused editor and viewport shrink indicate the keyboard covers it. Sign-in and Workspace selection remain document-scrollable.
- **Board and Card detail:** Scroll Columns horizontally with fixed tracks; keep headings aligned. Offer keyboard actions for moves, assignment, and selection. The Card Inspector has a `48px` header and a `960–1120px` detail frame with a `304–336px` property rail on wide screens. Below `1024px`, it uses the full viewport width and exposes properties through a separate control. Lead with status and title; a Gate precedes properties, dependencies, artifacts, then discussion and chronological activity. Keep mutable comments distinguishable from activity.
- **Inbox:** Show sender identity, subject, scope, and time in rows. An unread dot is neutral; reserve amber for an open Gate. Link to its Card and place the decision where it can be read in context.
- **Machines and Agents:** Organization Machines separates Local machines from Cloud connections and shows attachment by Workspace. The Workspace Agents hub shows attached-machine filters, Agent identity, source, runtime, readiness, and a direct conversation action. Open a detail dialog from the Agent name or Details; use a full-screen inspector on mobile and restore focus when it closes. Keep presence, credential state, provider availability, and permission distinct. Workspace Dispatch groups separates who can dispatch from the machines they can dispatch on.
- **Schedules & Triggers:** Put timing or event predicate, target, and next or last run in separate fields. Show ordered targets in the configuration and the actual selected target in run history. Human approval gets a decision treatment only when required.
- **Space Files:** Show file name, explicit version, author, and date in rows. Use mono for paths and version references and show conflict recovery inline.
- **Cloud consoles:** Billing and admin inherit the same tokens and form, table, notice, and empty-state rules. Display numerical comparisons with tabular figures; reserve warning and danger for actual operational states. Render only the actions available to the current caller.

## Public marketing site

The public marketing website (`site/`) maintains its own visual language, editorial typography, surface warmth, layout rhythm, and interactive showcase choreography in [`site/DESIGN.md`](site/DESIGN.md). Product previews embedded inside the site continue to inherit the shared primitives, neutral workspace tokens, status icons, and person/Agent shape distinctions defined above.

## Accessibility and internationalization

- Target WCAG AA: text at least `4.5:1`, essential graphical controls and focus at least `3:1` against adjacent colors. Decorative separators may be quieter. Do not rely on color to communicate status or selection.
- Use a `2px` focus outline with a `2px` offset, native controls, a logical heading order, and `44px` public navigation/control targets where practical. Keep horizontal board scrolling keyboard reachable and focus visible. Dragging has a keyboard alternative. Global single-key shortcuts are optional and inactive inside inputs.
- Keep headings and button labels flexible. Preserve reading order at `375px` and under zoom; never force document-wide horizontal scroll for a Board or command. Give localized strings their own types and reserve names, code, and identifiers for shared data. Treat CJK wrapping and Portuguese/Spanish label expansion as layout inputs.
- For `zh-CN`, `zh-TW`, `ja`, and `ko`, use `0` heading tracking and `1.2` line-height; choose a regional CJK sans fallback as defined in `tokens.css`. Taiwan uses PingFang TC / Microsoft JhengHei / Noto Sans CJK TC. Korean uses Apple SD Gothic Neo / Malgun Gothic / Noto Sans KR (or Noto Sans CJK KR), with `word-break: keep-all` and balanced display wrapping. Let French and German running text hyphenate using the document `lang`; keep headings, the hero, and controls unhyphenated, and test long labels at mobile widths.
- Arabic sets `dir="rtl"` on the page and uses a local Noto Sans Arabic variable font. Use `1.7` body line-height, `1.33` for display and `1.35` for section headings; disable negative tracking. Use `start`/`end` alignment and logical margins, padding, borders, radii, and insets. The rail and first Board Column move to inline start. Mirror direction-of-travel arrows only; logos, checkmarks, status shapes, and code are unchanged. Use isolated LTR spans for Card IDs, filenames, `space://` paths, and version tokens, and direction-isolated Latin names in mixed copy. Shell commands have an explicit LTR block; western digits are acceptable.
