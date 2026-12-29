import type { ReactNode } from "react";

const shapes = {
  menu: <path d="M2.5 4h11m-11 4h11m-11 4h11" />,
  sidebar: <path d="M2.5 3h11v10h-11zM6.5 3v10" />,
  reply: <path d="M6 3 2 7l4 4M2 7h6a5.5 5.5 0 0 1 5.5 5.5" />,
  back: <path d="M13.5 8h-11m4-4-4 4 4 4" />,
  forward: <path d="M2.5 8h11m-4-4 4 4-4 4" />,
  people: (
    <>
      <circle cx="6" cy="5" r="2.25" />
      <path d="M2 13v-1a4 4 0 0 1 8 0v1m1-10a2.25 2.25 0 0 1 0 4.3m.7 2a3.7 3.7 0 0 1 2.3 3V13" />
    </>
  ),
  calendar: <path d="M2.5 3.5h11v10h-11zM5.5 2v3m5-3v3m-8 2h11" />,
  clock: (
    <>
      <circle cx="8" cy="8" r="5.5" />
      <path d="M8 5v3l2 1.5" />
    </>
  ),
  gauge: <path d="M3.1 12a6 6 0 1 1 9.8 0H3.1ZM8 9l2.5-3" />,
  sliders: <path d="M2 4h12M2 8h12M2 12h12M8 2.5v3M5 6.5v3m6 1v3" />,
  lock: (
    <>
      <rect x="3.5" y="7" width="9" height="6.5" rx="1.4" />
      <path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2" />
    </>
  ),
  settings: (
    <>
      <circle cx="8" cy="8" r="2.5" />
      <path d="M8 1.8v2.1m0 8.2v2.1m6.2-6.2h-2.1m-8.2 0H1.8m10.6-4.4-1.5 1.5m-5.8 5.8-1.5 1.5m8.8 0-1.5-1.5M5.1 5.1 3.6 3.6" />
    </>
  ),
  download: <path d="M8 2v8m-3-3 3 3 3-3M3 11v2.5h10V11" />,
  file: <path d="M4 2.5h5l3 3v8H4zM9 2.5V6h3" />,
  fileText: <path d="M3 2h6l4 4v8H3zM9 2v4h4M5.5 8.5h5m-5 3h5" />,
  fileTable: <path d="M2.5 3h11v10h-11zM2.5 6.5h11M2.5 9.75h11M7 6.5V13" />,
  fileImage: <path d="M2 3h12v10H2zm0 8 3.5-4 3.2 4L11 8.5l3 3M10.5 5.5h.1" />,
  fileMedia: <path d="M2 3h12v10H2zm4.3 2.7L10.5 8l-4.2 2.3z" />,
  chevron: <path d="m4 6 4 4 4-4" />,
  check: <path d="m3 8 3 3 7-7" />,
  copy: <path d="M6 6h7v7H6zM10 3H3v7" />,
  mail: <path d="M2 4h12v8H2zM2 4l6 5 6-5" />,
  mailOpen: <path d="M2 6.5 8 2l6 4.5V13H2V6.5Zm0 0 6 4 6-4" />,
  archive: <path d="M2 3h12v3.5H2zM3 6.5V13h10V6.5M6.5 9h3" />,
  undo: <path d="M5.5 2.5 2 6l3.5 3.5M2 6h7a4 4 0 0 1 0 8H7" />,
  globe: (
    <>
      <circle cx="8" cy="8" r="6" />
      <ellipse cx="8" cy="8" rx="2.6" ry="6" />
      <path d="M2 8h12" />
    </>
  ),
  eye: (
    <>
      <path d="M1.5 8s2.5-4 6.5-4 6.5 4 6.5 4S12 12 8 12 1.5 8 1.5 8Z" />
      <circle cx="8" cy="8" r="1.5" />
    </>
  ),
  eyeOff: (
    <path d="m2 2 12 12M6 4.5c.6-.3 1.3-.5 2-.5 4 0 6.5 4 6.5 4a9.6 9.6 0 0 1-2 2.2M10 11.6c-.6.3-1.3.4-2 .4-4 0-6.5-4-6.5-4S2.3 6.7 3.7 5.6" />
  ),
  close: <path d="m4 4 8 8m0-8-8 8" />,
  plus: <path d="M8 3v10M3 8h10" />,
  minus: <path d="M3 8h10" />,
  search: (
    <>
      <circle cx="7" cy="7" r="4" />
      <path d="m10 10 3 3" />
    </>
  ),
  folder: <path d="M2 12.5h12v-8H8L6 3H2z" />,
  upload: <path d="M8 11V2m-3.5 3.5L8 2l3.5 3.5M2.5 10v3.5h11V10" />,
  attachment: (
    <path d="m5.5 9.5 5-5a2 2 0 0 1 3 3l-6 6a3.25 3.25 0 0 1-4.5-4.7l6-6" />
  ),
  mention: (
    <>
      <circle cx="8" cy="8" r="2.4" />
      <path d="M10.5 5.5V9c0 1.5 2.4 1.6 2.7-.6a5.4 5.4 0 1 0-2.6 4.4" />
    </>
  ),
  sun: (
    <>
      <circle cx="8" cy="8" r="2.8" />
      <path d="M8 1v1.5M8 13.5V15M1 8h1.5M13.5 8H15M3 3l1.1 1.1m7.8 7.8L13 13M13 3l-1.1 1.1m-7.8 7.8L3 13" />
    </>
  ),
  moon: <path d="M13.5 9A5.7 5.7 0 0 1 7 2.4a5.7 5.7 0 1 0 6.5 6.6z" />,
  monitor: <path d="M2 3h12v8H2zM8 11v2m-3 0h6" />,
  cloud: (
    <path d="M4.5 12a3 3 0 0 1-.6-5.9 4 4 0 0 1 7.7.8 2.6 2.6 0 0 1-.1 5.1Z" />
  ),
  logout: <path d="M7 3H3v10h4m3-8 3 3-3 3m-4-3h7" />,
  up: <path d="m4 10 4-4 4 4" />,
  down: <path d="m4 6 4 4 4-4" />,
  link: (
    <path d="m7 4 1.5-1.5a3 3 0 0 1 4 4L11 8M5 8 3.5 9.5a3 3 0 0 0 4 4L9 12m-3-2 4-4" />
  ),
  edit: <path d="m3 10 7.9-7.9 3 3L6 13H3zm6.5-6.5 3 3" />,
  trash: (
    <path d="M2.5 4.5h11m-7.5 0V2.8h4v1.7m2 0-.7 8.7H4.7L4 4.5m2.5 2.2v4m3-4v4" />
  ),
  send: <path d="m2 2 12 6-12 6 2-6-2-6Zm2 6h10" />,
  list: <path d="M6 4h7M6 8h7m-7 4h7M3 4h.01M3 8h.01M3 12h.01" />,
  orderedList: (
    <path d="M7 4.5h6M7 8h6m-6 3.5h6M2.5 4 4 3v4M2.5 10c0-1.5 3-1.5 3 0 0 1-2 1.5-3 3h3" />
  ),
  quote: (
    <path d="M6.5 5H3v4h3.5v-4ZM3 11.5c2 0 3.5-1.1 3.5-2.5M13 5H9.5v4H13V5Zm-3.5 6.5C11.5 11.5 13 10.4 13 9" />
  ),
  code: <path d="m5.5 4.5-4 3.5 4 3.5m5-7 4 3.5-4 3.5" />,
  codeBlock: <path d="M2 3h12v10H2zM5 6.5 6.5 8 5 9.5M8.5 9.5H11" />,
  boards: <path d="M2.5 3h11v10h-11zM6.2 3v10M9.8 3v10" />,
  inbox: <path d="M2 9 4.5 3h7L14 9v4H2V9h3.3l1.2 1.5h3L10.7 9H14" />,
  chat: <path d="M2 3h12v8H7l-4 2.5V11H2zM5 6.8h6" />,
  cards: <path d="M2.5 5h9v8h-9zM5 3h8.5v8M5 8h4m-4 2.5h3" />,
  cardPlus: <path d="M7 13H2.5V3h11v4M5 6h6M5 8.5h2m4.5 0v5m-2.5-2.5h5" />,
  bot: (
    <path d="M3 5h10v8H3zM8 5V2.5M6.5 2.5h3M1.5 8v2m13-2v2M6 8.5h.1m3.8 0h.1" />
  ),
  building: (
    <path d="M3.5 13.5V4l9-1.5v11h-9ZM6 6.5h.1m3.8 0h.1M6 9h.1m3.8 0h.1M8 13.5V11" />
  ),
  user: (
    <>
      <circle cx="8" cy="5" r="2.5" />
      <path d="M3 13.5v-1a3 3 0 0 1 3-3h4a3 3 0 0 1 3 3v1" />
    </>
  ),
  server: <path d="M2.5 3h11v4h-11zM2.5 9h11v4h-11zM5 5h.1M5 11h.1" />,
  refresh: <path d="M13 8a5 5 0 1 1-1.3-3.4M13 2.8v2.6h-2.6" />,
} satisfies Record<string, ReactNode>;

export type IconName = keyof typeof shapes;

export function Icon({
  name,
  className = "",
}: {
  name: IconName;
  className?: string;
}) {
  return (
    <svg
      viewBox="0 0 16 16"
      className={`ui-icon ${className}`}
      fill="none"
      stroke="currentColor"
      strokeWidth={
        name === "mailOpen" || name === "archive" || name === "undo" ? 1.5 : 1.4
      }
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {shapes[name]}
    </svg>
  );
}
