import { type Section } from "../routes";

export const navigation: { section: Section; label: string; icon: string }[] = [
  {
    section: "boards",
    label: "Boards",
    icon: "M3 3h12v12H3z M7 3v12 M11 3v12",
  },
  {
    section: "inbox",
    label: "Inbox",
    icon: "M2.5 10 5 4h8l2.5 6v4H2.5z M3 10h4l1 2h2l1-2h4",
  },
  {
    section: "channels",
    label: "Channels",
    icon: "M7 3 5 15m8-12-2 12M3 7h12M2 11h12",
  },
  {
    section: "dms",
    label: "Direct messages",
    icon: "M3 4h12v8H8l-4 3v-3H3z M6 8h6",
  },
  {
    section: "automation",
    label: "Automation",
    icon: "M10 2 4 10h5l-1 6 6-8H9z",
  },
  {
    section: "webhooks",
    label: "Outbound webhooks",
    icon: "M4 6h7l-3-3m3 3-3 3m6 3H7l3 3m-3-3 3-3",
  },
  {
    section: "files",
    label: "Files",
    icon: "M4 3h6l4 4v8H4z M10 3v4h4 M7 10h4",
  },
  {
    section: "overview",
    label: "Workspace overview",
    icon: "M3 3h12v12H3z M3 8h12 M8 8v7",
  },
  {
    section: "members",
    label: "Members & invites",
    icon: "M2.5 15v-2a3 3 0 0 1 3-3h4a3 3 0 0 1 3 3v2 M5 5.8a2.5 2.5 0 1 0 5 0 2.5 2.5 0 0 0-5 0 M12.5 10.3a3 3 0 0 1 3 3V15 M12.2 3.6a2.4 2.4 0 0 1 0 4.5",
  },
  {
    section: "fleet",
    label: "Fleet",
    icon: "M2.5 3.5h13v7h-13z M6 14.5h6 M9 10.5v4 M5 7h.1 M8 7h.1",
  },
  {
    section: "settings",
    label: "Workspace settings",
    icon: "M3 5h12 M3 9h12 M3 13h12 M6 3.5v3 M12 7.5v3 M7 11.5v3",
  },
  {
    section: "account",
    label: "Account & theme",
    icon: "M3 15v-2a3.5 3.5 0 0 1 3.5-3.5h5A3.5 3.5 0 0 1 15 13v2 M6.5 5.4a2.5 2.5 0 1 0 5 0 2.5 2.5 0 0 0-5 0",
  },
];

export function Icon({ path }: { path: string }) {
  return (
    <svg
      width="18"
      height="18"
      viewBox="0 0 18 18"
      fill="none"
      aria-hidden="true"
    >
      <path
        d={path}
        stroke="currentColor"
        strokeWidth="1.35"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
