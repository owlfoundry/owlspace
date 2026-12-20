import type { DemoCardKey, SiteCopy } from "../i18n/schema";
import { Avatar } from "./ui/Primitives";
import { demoCards, subcardProgress } from "./workspace-demo";

export function DemoPerson({
  demo,
  person,
}: {
  demo: SiteCopy["demo"];
  person: keyof SiteCopy["demo"]["people"];
}) {
  const name = demo.people[person];
  return (
    <Avatar
      name={name}
      mark={name.slice(0, 1)}
      tone={{ maya: 4, nora: 1, leo: 2 }[person]}
    />
  );
}

const iconPaths = {
  clock: "M10 3a7 7 0 1 1 0 14 7 7 0 0 1 0-14Zm0 3v4l2.5 1.5",
  board: "M3 5h14v10H3zM7.7 5v10m4.6-10v10",
  inbox: "M3 11l2.6-6h8.8l2.6 6v4H3zM3 11h4l1 2h4l1-2h4",
  fleet: "M3 4.5h14v9H3zM7 16h6m-3-2.5V16",
  files: "M3 5h5l2 2h7v9H3z",
  link: "M8 12l4-4m-6 5-1 1a2.1 2.1 0 0 0 3 3l3-3m-2-8 3-3a2.1 2.1 0 0 1 3 3l-1 1",
  file: "M5 2.5h6l4 4v11H5zm6 0v4h4M8 11h4m-4 3h4",
  arrow: "M3.5 10h12m-4-4 4 4-4 4",
  shield: "M10 2.5 16 5v4c0 3.3-2.4 6.5-6 8-3.6-1.5-6-4.7-6-8V5z",
  terminal: "M3 4h14v12H3zm3 4 2 2-2 2m4 0h4",
  hash: "M7.5 3.5 5.5 16.5m9-13-2 13M3.5 7.5h13m-14 5h13",
  chat: "M3.5 5.5h13v8.5H8.5L5 16.5V14H3.5z",
  check: "M4.5 10.5 8 14l7.5-8",
} as const;

export function DemoIcon({ name }: { name: keyof typeof iconPaths }) {
  return (
    <svg
      aria-hidden="true"
      className={`ui-icon${name === "arrow" ? " directional-icon" : ""}`}
      viewBox="0 0 20 20"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d={iconPaths[name]} />
    </svg>
  );
}

const priorityPaths = {
  low: "M3 12v-3",
  medium: "M3 12v-3m5 3V6",
  high: "M3 12v-3m5 3V6m5 6V3",
  urgent: "M8 3v6m0 3h.1",
} as const;

// Same glyph and semantic states as the app's CardPresentation.
export function DemoPriority({
  demo,
  card,
}: {
  demo: SiteCopy["demo"];
  card: DemoCardKey;
}) {
  const { priority } = demoCards[card];
  return (
    <span className="demo-priority" data-priority={priority}>
      <svg
        viewBox="0 0 16 16"
        className="ui-icon priority-icon"
        data-priority={priority}
        aria-hidden="true"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.6"
        strokeLinecap="round"
      >
        <path d={priorityPaths[priority]} />
      </svg>
      {demo.priority[priority]}
    </span>
  );
}

export function DemoCardMeta({
  demo,
  card,
}: {
  demo: SiteCopy["demo"];
  card: DemoCardKey;
}) {
  const { swatch } = demoCards[card];
  return (
    <>
      <span className="swatch-pill" data-swatch={swatch}>
        <span className="swatch-dot" aria-hidden="true" />
        {demo.labels[card]}
      </span>
      {card === "onboarding" && (
        <bdi dir="ltr" className="ui-id" aria-label={demo.subcards}>
          {subcardProgress}
        </bdi>
      )}
    </>
  );
}
