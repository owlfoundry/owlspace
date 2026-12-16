import { useEffect, useRef, useState } from "react";
import type { SiteCopy } from "../i18n/schema";
import { DemoAgent } from "./DemoAgent";
import { DemoCardMeta, DemoIcon, DemoPerson } from "./DemoVisuals";
import { savedViewContent, savedViews, type SavedView } from "./landing-demos";
import { StatusIcon } from "./ui/StatusIcon";
import { demoCards, releaseVersion } from "./workspace-demo";

export type SavedViewsProps = {
  demo: SiteCopy["demo"];
  copy: SiteCopy["story"]["views"];
};

export function SavedViewsPreview({ demo, copy }: SavedViewsProps) {
  const [view, setView] = useState<SavedView>("all");
  const interacted = useRef(false);
  const list = useRef<HTMLUListElement>(null);
  const content = savedViewContent(view);
  useEffect(() => {
    if (!interacted.current) return;
    if (
      !list.current ||
      window.matchMedia("(prefers-reduced-motion: reduce)").matches
    )
      return;
    const animation = list.current.animate(
      [
        { opacity: 0.6, transform: "translateY(6px)" },
        { opacity: 1, transform: "translateY(0)" },
      ],
      { duration: 270, easing: "cubic-bezier(0.22, 1, 0.36, 1)" },
    );
    return () => animation.cancel();
  }, [view]);

  return (
    <div className="saved-views">
      <div className="story-window-header">
        <DemoIcon name="board" />
        {demo.board}
        <span className="ui-pill">
          <bdi dir="ltr">{releaseVersion}</bdi>
        </span>
      </div>
      <div className="saved-views-toolbar" aria-label={copy.label} role="group">
        {savedViews.map((value, index) => (
          <button
            key={value}
            type="button"
            aria-controls="saved-view-cards"
            aria-pressed={value === view}
            onClick={() => {
              interacted.current = true;
              setView(value);
            }}
          >
            {copy.filters[index]}
          </button>
        ))}
      </div>
      <ul
        className="saved-view-cards"
        id="saved-view-cards"
        ref={list}
        aria-live="polite"
      >
        {content.cards.map((key) => {
          const onboarding = key === "onboarding";
          return (
            <li
              key={key}
              className="saved-card"
              id={onboarding ? "story-campaign-card" : undefined}
              tabIndex={onboarding ? -1 : undefined}
            >
              <div className="saved-card-row">
                <StatusIcon kind={onboarding ? "blocked" : "ready"} />
                <bdi dir="ltr" className="ui-id">
                  {demoCards[key].id}
                </bdi>
                <strong>{demo.cards[key].title}</strong>
              </div>
              <div className="saved-card-meta">
                <DemoCardMeta demo={demo} card={key} />
                {onboarding ? (
                  <DemoAgent demo={demo} agent="builder" state="ready" />
                ) : (
                  <DemoPerson
                    demo={demo}
                    person={key === "polish" ? "leo" : "nora"}
                  />
                )}
              </div>
              {onboarding && content.showSubcards && (
                <ul className="saved-tree" aria-label={demo.subcards}>
                  {copy.subtasks.map((title, index) => (
                    <li key={title}>
                      <StatusIcon kind={index < 2 ? "done" : "ready"} />
                      <span className="sr-only">
                        {index < 2 ? demo.columns.done : demo.columns.ready}
                        :{" "}
                      </span>
                      {title}
                    </li>
                  ))}
                </ul>
              )}
              {onboarding && view === "decisions" && (
                <p className="saved-decision">{demo.gate.question}</p>
              )}
            </li>
          );
        })}
        {content.showArchive && (
          <li className="saved-archive">
            <DemoIcon name="clock" />
            <bdi dir="ltr" className="ui-id">
              {demoCards.brand.id}
            </bdi>
            {copy.archive}
          </li>
        )}
      </ul>
    </div>
  );
}
