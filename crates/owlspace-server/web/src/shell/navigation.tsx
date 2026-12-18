import { type Section } from "../routes";

export const navigation: { section: Section; icon: string }[] = [
  {
    section: "boards",
    icon: "M3 3h12v12H3z M7 3v12 M11 3v12",
  },
  {
    section: "inbox",
    icon: "M2.5 10 5 4h8l2.5 6v4H2.5z M3 10h4l1 2h2l1-2h4",
  },
  {
    section: "channels",
    icon: "M7 3 5 15m8-12-2 12M3 7h12M2 11h12",
  },
  {
    section: "dms",
    icon: "M3 4h12v8H8l-4 3v-3H3z M6 8h6",
  },
  {
    section: "files",
    icon: "M4 3h6l4 4v8H4z M10 3v4h4 M7 10h4",
  },
  {
    section: "agents",
    icon: "M4 6h10v8H4z M9 3v3 M2 9h2m10 0h2M7 9h.1m4 0h.1m-4 3h4",
  },
  {
    section: "for-agents",
    icon: "M3 5h12 M3 9h12 M3 13h12 M9 3.5v3 M6 7.5v3 M12 11.5v3",
  },
  {
    section: "settings",
    icon: "M3 5h12 M3 9h12 M3 13h12 M6 3.5v3 M12 7.5v3 M7 11.5v3",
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
