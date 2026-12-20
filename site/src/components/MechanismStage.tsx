import { useEffect, useReducer, useRef, useState } from "react";
import type { SiteCopy } from "../i18n/schema";
import { DemoAgent } from "./DemoAgent";
import { DemoIcon, DemoPerson, DemoPriority } from "./DemoVisuals";
import {
  initialMechanism,
  mechanismInterval,
  mechanismReducer,
  mechanismSteps,
  type MechanismStep,
} from "./landing-demos";
import { StatusIcon } from "./ui/StatusIcon";
import { demoCards, releaseVersion } from "./workspace-demo";

export type MechanismProps = {
  demo: SiteCopy["demo"];
  copy: SiteCopy["mechanism"];
};

export function MechanismStage({ demo, copy }: MechanismProps) {
  const [{ step, autoplay }, dispatch] = useReducer(
    mechanismReducer,
    initialMechanism,
  );
  const root = useRef<HTMLDivElement>(null);
  const bar = useRef<HTMLSpanElement>(null);
  const progress = useRef<Animation | null>(null);
  const [visible, setVisible] = useState(false);
  const [reduced, setReduced] = useState(false);
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const playing = visible && !reduced && autoplay && !hovered && !focused;
  const canAdvance = useRef(false);

  useEffect(() => {
    const media = window.matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => setReduced(media.matches);
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);

  useEffect(() => {
    const panel = root.current;
    if (!panel) return;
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
          { threshold: 0.2 },
        );
    observer?.observe(panel);
    document.addEventListener("visibilitychange", update);
    return () => {
      observer?.disconnect();
      document.removeEventListener("visibilitychange", update);
    };
  }, []);

  useEffect(() => {
    if (reduced || !bar.current) return;
    // One clock drives the visual fill and the next step. Pausing it preserves elapsed time.
    const animation = bar.current.animate(
      [{ transform: "scaleX(0)" }, { transform: "scaleX(1)" }],
      { duration: mechanismInterval, fill: "both" },
    );
    animation.pause();
    progress.current = animation;
    animation.onfinish = () => {
      if (canAdvance.current) dispatch({ type: "elapsed", step });
    };
    return () => {
      animation.onfinish = null;
      animation.cancel();
      progress.current = null;
    };
  }, [step, reduced]);

  useEffect(() => {
    canAdvance.current = playing;
    const animation = progress.current;
    if (!animation) return;
    if (!playing) animation.pause();
    else if (animation.playState === "finished")
      dispatch({ type: "elapsed", step });
    else animation.play();
  }, [playing, step, reduced]);

  return (
    <div
      className="mechanism-theater dark-stage"
      data-mechanism-step={step}
      ref={root}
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
      <div className="mechanism-narrative">
        <div className="mechanism-kicker">
          <p className="eyebrow">
            <span aria-hidden="true">02</span>
            {copy.engine}
          </p>
          {!reduced && (
            <button
              type="button"
              className="mechanism-play ui-button ui-button--quiet"
              aria-controls="mechanism-scenes"
              onClick={() => {
                if (!autoplay) setFocused(false);
                dispatch({ type: "toggle" });
              }}
            >
              <svg
                className="ui-icon"
                aria-hidden="true"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinecap="round"
              >
                <path d={autoplay ? "M6 4v8m4-8v8" : "m6 4 6 4-6 4z"} />
              </svg>
              {autoplay ? demo.preview.pause : demo.preview.resume}
            </button>
          )}
        </div>
        <h2 className="display-title" id="mechanism-title">
          {copy.title}
        </h2>
        <ol className="mechanism-steps">
          {mechanismSteps.map((index) => (
            <li key={index} data-selected={step === index}>
              <button
                type="button"
                aria-current={step === index ? "step" : undefined}
                aria-controls="mechanism-scenes"
                onClick={() => {
                  canAdvance.current = false;
                  dispatch({ type: "select", step: index });
                }}
              >
                <bdi dir="ltr" className="mechanism-number">
                  0{index + 1}
                </bdi>
                <strong>{copy.steps[index].title}</strong>
              </button>
              <div
                className="mechanism-step-detail"
                aria-hidden={step !== index}
              >
                <p>{copy.steps[index].text}</p>
              </div>
              {step === index && (
                <span className="mechanism-progress" aria-hidden="true">
                  <span ref={bar} />
                </span>
              )}
            </li>
          ))}
        </ol>
      </div>
      <div
        className="mechanism-monitor"
        id="mechanism-scenes"
        data-mechanism-step={step}
        data-in-view={visible}
      >
        <div className="mechanism-monitor-bar">
          <span aria-hidden="true" />
          <bdi>{demo.workspace}</bdi>
          <bdi dir="ltr">{releaseVersion}</bdi>
        </div>
        <div className="mechanism-scenes">
          {mechanismSteps.map((index) => (
            <div
              key={index}
              className="mechanism-scene"
              data-active={step === index}
              aria-hidden={step !== index}
            >
              <MechanismScene scene={index} copy={copy} demo={demo} />
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}

function MechanismScene({
  scene,
  copy,
  demo,
}: MechanismProps & { scene: MechanismStep }) {
  const boardTitle = (
    <p className="mechanism-label">
      <DemoIcon name="board" />
      {copy.board}
    </p>
  );
  const engineTitle = (
    <p className="mechanism-label">
      <DemoIcon name="terminal" />
      {copy.engine}
    </p>
  );
  const signal = (
    <div className="mechanism-signal" aria-hidden="true">
      <span />
      <DemoIcon name="arrow" />
    </div>
  );
  switch (scene) {
    case 0:
      return (
        <>
          <div className="mechanism-pane">
            {boardTitle}
            <div className="mechanism-node mechanism-card-start">
              <div className="mechanism-card-meta">
                <span className="swatch-pill" data-swatch="teal">
                  <StatusIcon kind="ready" />
                  {demo.columns.ready}
                </span>
                <DemoPriority demo={demo} card="onboarding" />
              </div>
              <p>
                <bdi dir="ltr" className="ui-id">
                  {demoCards.onboarding.id}
                </bdi>{" "}
                <strong>{demo.cards.onboarding.title}</strong>
              </p>
            </div>
            <div className="mechanism-node mechanism-comment">
              <DemoPerson demo={demo} person="maya" />
              <p>
                <bdi dir="ltr" className="mention">
                  @Builder
                </bdi>{" "}
                {copy.steering}
              </p>
            </div>
          </div>
          {signal}
          <div className="mechanism-pane">
            {engineTitle}
            <div className="mechanism-node mechanism-device">
              <DemoAgent demo={demo} agent="builder" state="running" />
              <bdi dir="ltr" className="ui-id">
                Claude Code · macbook-pro
              </bdi>
              <div className="mechanism-stream" aria-hidden="true">
                <span />
                <span />
              </div>
            </div>
            <div className="mechanism-node mechanism-steered">
              <DemoIcon name="chat" />
              <p>{copy.retained}</p>
            </div>
          </div>
        </>
      );
    case 1:
      return (
        <>
          <div className="mechanism-pane">
            {boardTitle}
            <div className="mechanism-node">
              <span className="swatch-pill" data-swatch="teal">
                <StatusIcon kind="active" />
                {demo.columns.active}
              </span>
              <p>
                <bdi dir="ltr" className="ui-id">
                  {demoCards.onboarding.id}
                </bdi>{" "}
                {demo.cards.onboarding.title}
              </p>
              <DemoAgent demo={demo} agent="builder" state="running" />
              <bdi dir="ltr" className="ui-id">
                {demoCards.onboarding.file}
              </bdi>
            </div>
          </div>
          {signal}
          <div className="mechanism-pane">
            <p className="mechanism-label">
              <DemoIcon name="files" />
              {copy.packet}
            </p>
            <ul className="mechanism-packet">
              {[
                copy.releaseRules,
                "product-decisions.md",
                "release-checklist",
                demoCards.onboarding.file,
                "GitHub · Linear · Notion",
              ].map((value, index) => (
                <li
                  key={value}
                  data-swatch={
                    (["teal", "indigo", "violet", "blue", "emerald"] as const)[
                      index
                    ]
                  }
                >
                  <span className="swatch-dot" aria-hidden="true" />
                  <strong>{copy.context[index]}</strong>
                  <bdi dir={index === 0 ? undefined : "ltr"}>{value}</bdi>
                </li>
              ))}
            </ul>
          </div>
        </>
      );
    case 2:
      return (
        <>
          <div className="mechanism-pane">
            <p className="mechanism-label">
              <DemoIcon name="inbox" />
              {demo.inbox} · {demo.people.maya}
            </p>
            <div className="mechanism-node mechanism-decision">
              <span className="swatch-pill" data-swatch="amber">
                <StatusIcon kind="blocked" />
                {demo.gate.label}
              </span>
              <p>{demo.gate.question}</p>
              <span className="mechanism-approved">
                <DemoIcon name="check" />
                {demo.gate.approved}
              </span>
              <bdi dir="ltr" className="ui-id">
                {demoCards.onboarding.file}
              </bdi>
            </div>
          </div>
          {signal}
          <div className="mechanism-pane">
            <p className="mechanism-label">
              <DemoIcon name="link" />
              {copy.parallel}
            </p>
            <div className="mechanism-node">
              <DemoAgent demo={demo} agent="scout" state="running" />
              <p>
                <bdi dir="ltr" className="ui-id">
                  {demoCards.feedback.id}
                </bdi>{" "}
                {demo.cards.feedback.title}
              </p>
              <bdi dir="ltr" className="ui-id">
                {demoCards.feedback.file}
              </bdi>
            </div>
            <div className="mechanism-dependency" aria-hidden="true" />
            <div className="mechanism-node mechanism-unlocked">
              <span className="swatch-pill" data-swatch="teal">
                <StatusIcon kind="ready" />
                {demo.preview.unlocked}
              </span>
              <p>
                <bdi dir="ltr" className="ui-id">
                  {demoCards.release.id}
                </bdi>{" "}
                {demo.cards.release.title}
              </p>
            </div>
          </div>
        </>
      );
    case 3:
      return (
        <>
          <div className="mechanism-pane">
            {boardTitle}
            <div className="mechanism-node mechanism-device">
              <DemoAgent demo={demo} agent="space" state="running" />
              <p>{copy.scheduled}</p>
              <div className="mechanism-schedule-meta">
                <bdi dir="ltr" className="ui-id">
                  09:00
                </bdi>
                <span className="mechanism-cron" aria-hidden="true">
                  <span />
                  <span />
                  <span />
                </span>
              </div>
            </div>
          </div>
          {signal}
          <div className="mechanism-pane">
            {engineTitle}
            <div className="mechanism-node mechanism-guard">
              <bdi dir="ltr">Loop Guard</bdi>
              <div className="mechanism-meter" aria-hidden="true">
                {Array.from({ length: 10 }, (_, index) => (
                  <span key={index} />
                ))}
              </div>
              <span className="swatch-pill" data-swatch="amber">
                <DemoIcon name="shield" />
                {copy.stopped}
              </span>
              <p>
                <DemoIcon name="inbox" />
                {copy.notified}
              </p>
            </div>
          </div>
        </>
      );
  }
}
