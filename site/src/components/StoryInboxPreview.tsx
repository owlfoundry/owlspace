import { useState } from "react";
import type { SiteCopy } from "../i18n/schema";
import { DemoIcon } from "./DemoVisuals";
import { CheckIcon } from "./Icons";
import { StatusIcon } from "./ui/StatusIcon";
import { demoCards } from "./workspace-demo";

export type StoryInboxProps = {
  demo: SiteCopy["demo"];
};

type StoryInboxKey = "decision" | "mention" | "update" | "system";

export function StoryInboxPreview({ demo }: StoryInboxProps) {
  const [done, setDone] = useState<StoryInboxKey[]>([]);
  const remaining = 4 - done.length;
  const { categories, items } = demo.inboxView;

  function toggle(key: StoryInboxKey) {
    setDone((current) =>
      current.includes(key)
        ? current.filter((item) => item !== key)
        : [...current, key],
    );
  }

  return (
    <div className="story-window">
      <div className="story-window-header">
        <DemoIcon name="inbox" />
        {demo.inbox}
        <span className="story-inbox-actions">
          {done.length > 0 && (
            <button
              type="button"
              className="story-inbox-restore"
              onClick={() => setDone([])}
            >
              {demo.inboxView.restore}
            </button>
          )}
          <span
            className="ui-pill story-inbox-count"
            data-zero={remaining === 0}
            role="status"
          >
            <bdi dir="ltr">{remaining}</bdi>
          </span>
        </span>
      </div>
      <ul className="story-inbox">
        <li className={done.includes("decision") ? "is-done" : undefined}>
          <a href="#story-campaign-card" className="story-inbox-decision">
            <span className="story-row-icon">
              <StatusIcon kind="blocked" />
            </span>
            <span>
              <span className="story-inbox-title">
                <strong>
                  <bdi dir="ltr">{demoCards.onboarding.id}</bdi>{" "}
                  {demo.cards.onboarding.title}
                </strong>
                <span className="swatch-pill" data-swatch="amber">
                  {categories.action}
                </span>
              </span>
              <small>{items.actionReady}</small>
            </span>
          </a>
          <button
            type="button"
            className="story-inbox-check"
            aria-pressed={done.includes("decision")}
            aria-label={`${demo.inboxView.markDone}: ${demo.cards.onboarding.title}`}
            onClick={() => toggle("decision")}
          >
            <CheckIcon className="ui-icon" />
          </button>
        </li>
        <li className={done.includes("mention") ? "is-done" : undefined}>
          <a className="story-inbox-row" href="#story-release-channel">
            <span className="story-row-icon" aria-hidden="true">
              @
            </span>
            <span>
              <span className="story-inbox-title">
                <strong>
                  <bdi dir="ltr">#release</bdi>
                </strong>
                <span className="swatch-pill" data-swatch="blue">
                  {categories.mention}
                </span>
              </span>
              <small>{items.channelMention}</small>
            </span>
          </a>
          <button
            type="button"
            className="story-inbox-check"
            aria-pressed={done.includes("mention")}
            aria-label={`${demo.inboxView.markDone}: #release`}
            onClick={() => toggle("mention")}
          >
            <CheckIcon className="ui-icon" />
          </button>
        </li>
        <li className={done.includes("update") ? "is-done" : undefined}>
          <div className="story-inbox-row">
            <span className="story-row-icon">
              <StatusIcon kind="done" />
            </span>
            <span>
              <span className="story-inbox-title">
                <strong>
                  <bdi dir="ltr">{demoCards.release.id}</bdi>{" "}
                  {demo.cards.release.title}
                </strong>
                <span className="swatch-pill" data-swatch="teal">
                  {categories.update}
                </span>
              </span>
              <small>{items.updateWorking}</small>
            </span>
          </div>
          <button
            type="button"
            className="story-inbox-check"
            aria-pressed={done.includes("update")}
            aria-label={`${demo.inboxView.markDone}: ${demo.cards.release.title}`}
            onClick={() => toggle("update")}
          >
            <CheckIcon className="ui-icon" />
          </button>
        </li>
        <li className={done.includes("system") ? "is-done" : undefined}>
          <div className="story-inbox-row">
            <span className="story-row-icon">
              <DemoIcon name="shield" />
            </span>
            <span>
              <span className="story-inbox-title">
                <strong>
                  <bdi dir="ltr">Loop Guard</bdi>
                </strong>
                <span className="swatch-pill" data-swatch="slate">
                  {categories.system}
                </span>
              </span>
              <small>{items.systemGuard}</small>
            </span>
          </div>
          <button
            type="button"
            className="story-inbox-check"
            aria-pressed={done.includes("system")}
            aria-label={`${demo.inboxView.markDone}: Loop Guard`}
            onClick={() => toggle("system")}
          >
            <CheckIcon className="ui-icon" />
          </button>
        </li>
      </ul>
    </div>
  );
}
