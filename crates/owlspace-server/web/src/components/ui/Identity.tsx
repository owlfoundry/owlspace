import { codeLabel } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
function avatarTone(name: string) {
  let hash = 0;
  for (const character of name.trim().normalize("NFC").toLowerCase()) {
    hash = (Math.imul(hash, 31) + (character.codePointAt(0) ?? 0)) >>> 0;
  }
  return hash % 7;
}

export function Avatar({
  name,
  size = "sm",
}: {
  name: string;
  size?: "sm" | "lg";
}) {
  const trimmed = name.trim();
  return (
    <span
      className={`avatar avatar--${size}`}
      data-avatar-tone={avatarTone(name)}
      aria-hidden="true"
    >
      {Array.from(trimmed)[0]?.toLocaleUpperCase() ?? "?"}
    </span>
  );
}
export function AgentBadge({
  name,
  image,
  status,
  mono,
}: {
  name: string;
  image?: string;
  mono?: boolean;
  status: "online" | "busy" | "offline" | "unknown";
}) {
  const { t } = useLocale();
  return (
    <span
      className="agent-badge"
      data-avatar-tone={avatarTone(name)}
      role="img"
      aria-label={`${name}: ${codeLabel(t, status)}`}
    >
      {image ? (
        <img src={image} alt="" data-mono={mono || undefined} />
      ) : (
        Array.from(name)[0]
      )}
      <i className={`presence presence--${status}`} />
    </span>
  );
}

export function WorkspaceMark({ name }: { name: string }) {
  return (
    <span className="workspace-mark" aria-hidden="true">
      {Array.from(name.trim())[0]?.toLocaleUpperCase() ?? "?"}
    </span>
  );
}
