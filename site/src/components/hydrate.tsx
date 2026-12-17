import { hydrateRoot } from "react-dom/client";
import type { SiteCopy } from "../i18n/schema";
import type { HeaderControlsProps } from "./HeaderControls";
import type { MechanismProps } from "./MechanismStage";
import type { SavedViewsProps } from "./SavedViewsPreview";
import type { StoryInboxProps } from "./StoryInboxPreview";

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

function whenVisible(root: HTMLElement, load: () => Promise<void>) {
  if (!("IntersectionObserver" in window)) {
    void load();
    return;
  }
  const observer = new IntersectionObserver(
    (entries) => {
      if (!entries.some((entry) => entry.isIntersecting)) return;
      observer.disconnect();
      void load();
    },
    { rootMargin: "240px" },
  );
  observer.observe(root);
}

export function hydrateCliWhenVisible(root: HTMLElement) {
  whenVisible(root, async () => {
    const { CliShowcase } = await import("./CliShowcase");
    const cli: SiteCopy["cli"] = JSON.parse(root.dataset.props ?? "{}");
    hydrateRoot(root, <CliShowcase cli={cli} />);
  });
}

export function hydrateMechanismWhenVisible(root: HTMLElement) {
  whenVisible(root, async () => {
    const { MechanismStage } = await import("./MechanismStage");
    const props: MechanismProps = JSON.parse(root.dataset.props ?? "{}");
    hydrateRoot(root, <MechanismStage {...props} />);
  });
}

export function hydrateViewsWhenVisible(root: HTMLElement) {
  whenVisible(root, async () => {
    const { SavedViewsPreview } = await import("./SavedViewsPreview");
    const props: SavedViewsProps = JSON.parse(root.dataset.props ?? "{}");
    hydrateRoot(root, <SavedViewsPreview {...props} />);
  });
}

export function hydrateStoryInboxWhenVisible(root: HTMLElement) {
  whenVisible(root, async () => {
    const { StoryInboxPreview } = await import("./StoryInboxPreview");
    const props: StoryInboxProps = JSON.parse(root.dataset.props ?? "{}");
    hydrateRoot(root, <StoryInboxPreview {...props} />);
  });
}
