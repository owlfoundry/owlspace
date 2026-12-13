import { codeLabel } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
export function Avatar({ name }: { name: string }) {
  return (
    <span className="avatar" aria-hidden="true">
      {Array.from(name.trim())[0]?.toLocaleUpperCase() ?? "?"}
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
