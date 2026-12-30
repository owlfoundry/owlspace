---
name: uiux-polish
description: Build and refine frontend pages and interactions with strong visual taste, proactive polish, and lightweight iteration. Use for UI implementation and visual or interaction improvements in site/ or web/.
---

# UI/UX Polish

**Exercise visual taste and own the finished result.** Working functionality and assembled components are not enough. Notice awkward proportions, weak hierarchy, inconsistent spacing, poor alignment, distracting colors, and unclear interactions. Resolve those problems yourself within the affected page or flow rather than waiting for the user to point them out. Polish means purposeful choices, not extra decoration.

**Be proactive in judgment and lightweight in execution.** Look and adjust as you build. Avoid lengthy plans, separate acceptance exercises, and repeated polish cycles without meaningful improvement. Ask only when a real product tradeoff or visual direction needs the user's decision.

- Follow [DESIGN.md](../../../DESIGN.md) for app and shared product primitives (semantic color tokens, Geist/Geist Mono, light/dark parity, and RTL/CJK rules), [site/DESIGN.md](../../../site/DESIGN.md) for the public marketing site's visual language, editorial typography, and interactive showcase motion, plus [spec/10](../../../spec/10-pwa-ui-operations-and-tech-stack.md) for PWA and strict zero-`'unsafe-inline'` CSP constraints.
- For multilingual `site/` changes, verify layout resilience across all 10 locales (`en`, `zh`, `zh-tw`, `ja`, `ko`, `es`, `pt-br`, `fr`, `de`, `ar`). Check text wrapping, CJK line heights, and Arabic RTL layout.
- Consider the complete affected interaction, including entry points, keyboard focus, hover/active states, and error or empty states.
- Open the rendered page in a real browser (both light and dark themes, desktop and mobile viewports where relevant) and fix obvious rough edges before handing off.
- When opening or updating a PR with visible `site/` or `web/` changes, include crisp before/after or desktop/mobile screenshots (plus the live `preview.owlspace.app` URL for `site/` changes) in the PR description per [CONTRIBUTING.md](../../../CONTRIBUTING.md#visuals-diagrams-and-ui-screenshots); never commit temporary review screenshots into Git.
- Keep validation proportional under [CONTRIBUTING.md](../../../CONTRIBUTING.md#local-validation) (`make site-check` and `make site-build` for `site/`). Reuse passing checks and avoid adding tests that merely mirror CSS classes.

Work directly toward a polished result and a prompt handoff. State what changed and any material validation limitation briefly.
