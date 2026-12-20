import { useEffect, useRef, useState } from "react";
import type { SiteCopy } from "../i18n/schema";
import { DemoAgent } from "./DemoAgent";
import {
  DemoCardMeta,
  DemoIcon,
  DemoPerson,
  DemoPriority,
} from "./DemoVisuals";
import { savedViewContent, savedViews, type SavedView } from "./landing-demos";
import { StatusIcon } from "./ui/StatusIcon";
import { demoCards, releaseVersion } from "./workspace-demo";

export type SavedViewsProps = {
  demo: SiteCopy["demo"];
  copy: SiteCopy["story"]["views"];
};

const savedViewsInterval = 4200;

export function SavedViewsPreview({ demo, copy }: SavedViewsProps) {
  const [view, setView] = useState<SavedView>("all");
  const [autoplay, setAutoplay] = useState(true);
  const [visible, setVisible] = useState(false);
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const [reduced, setReduced] = useState(false);
  const mounted = useRef(false);
  const root = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const content = savedViewContent(view);
  const playing = visible && autoplay && !hovered && !focused && !reduced;

  useEffect(() => {
    const media = window.matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => setReduced(media.matches);
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);

  useEffect(() => {
    const node = root.current;
    if (!node) return;
    let intersects = !("IntersectionObserver" in window);
    const update = () => setVisible(intersects && !document.hidden);
    update();
    const observer = intersects
      ? undefined
      : new IntersectionObserver(
          ([entry]) => {
            intersects = Boolean(entry?.isIntersecting);
            update();
          },
          { threshold: 0.3 },
        );
    observer?.observe(node);
    document.addEventListener("visibilitychange", update);
    return () => {
      observer?.disconnect();
      document.removeEventListener("visibilitychange", update);
    };
  }, []);

  useEffect(() => {
    if (!playing) return;
    const timer = window.setTimeout(() => {
      setView((current) => {
        const nextIndex = (savedViews.indexOf(current) + 1) % savedViews.length;
        return savedViews[nextIndex];
      });
    }, savedViewsInterval);
    return () => window.clearTimeout(timer);
  }, [playing, view]);

  useEffect(() => {
    if (!mounted.current) {
      mounted.current = true;
      return;
    }
    if (!list.current || reduced) return;
    const items = Array.from(list.current.children);
    const animations = items.map((item, index) =>
      item.animate(
        [
          { opacity: 0.45, transform: "translateY(8px)" },
          { opacity: 1, transform: "translateY(0)" },
        ],
        {
          duration: 300,
          delay: index * 45,
          fill: "backwards",
          easing: "cubic-bezier(0.22, 1, 0.36, 1)",
        },
      ),
    );
    return () => animations.forEach((animation) => animation.cancel());
  }, [view, reduced]);

  return (
    <div
      className="saved-views"
      ref={root}
      data-playing={playing}
      onPointerEnter={(event) => {
        if (event.pointerType === "mouse") setHovered(true);
      }}
      onPointerLeave={() => setHovered(false)}
      onFocusCapture={() => setFocused(true)}
      onBlurCapture={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget))
          setFocused(false);
      }}
    >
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
              setAutoplay(false);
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
              <div className="saved-card-title">
                <StatusIcon kind={onboarding ? "blocked" : "ready"} />
                <span className="sr-only">
                  {onboarding ? demo.columns.blocked : demo.columns.ready}:{" "}
                </span>
                <bdi dir="ltr" className="ui-id">
                  {demoCards[key].id}
                </bdi>
                <strong>{demo.cards[key].title}</strong>
              </div>
              <div className="saved-card-meta">
                <DemoPriority demo={demo} card={key} />
                <DemoCardMeta demo={demo} card={key} />
              </div>
              <div className="saved-card-owner">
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
