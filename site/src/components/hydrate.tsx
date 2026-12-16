import { hydrateRoot } from "react-dom/client";
import type { SiteCopy } from "../i18n/schema";
import type { HeaderControlsProps } from "./HeaderControls";

// The static site serves a strict same-origin CSP. Hydrate the server-rendered
// regions from the external entry instead of Astro's inline client:* bootstrap.
export async function hydrateHeader(root: HTMLElement) {
  const { HeaderControls } = await import("./HeaderControls");
  const props: HeaderControlsProps = JSON.parse(root.dataset.props ?? "{}");
  hydrateRoot(root, <HeaderControls {...props} />);
}

export async function hydrateWorkspace(root: HTMLElement) {
  const { InteractiveWorkspace } = await import("./InteractiveWorkspace");
  const demo: SiteCopy["demo"] = JSON.parse(root.dataset.props ?? "{}");
  hydrateRoot(root, <InteractiveWorkspace demo={demo} />);
}

export function hydrateCliWhenVisible(root: HTMLElement) {
  const observer = new IntersectionObserver(
    (entries) => {
      if (!entries.some((entry) => entry.isIntersecting)) return;
      observer.disconnect();
      void loadCli();
    },
    { rootMargin: "160px" },
  );
  observer.observe(root);

  async function loadCli() {
    const { CliShowcase } = await import("./CliShowcase");
    const cli: SiteCopy["cli"] = JSON.parse(root.dataset.props ?? "{}");
    hydrateRoot(root, <CliShowcase cli={cli} />);
  }
}
