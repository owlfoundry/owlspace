import { useState } from "react";
import { trustedAvatarUrl } from "../../api/avatar";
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
  src,
  size = "sm",
}: {
  name: string;
  src?: string | null | undefined;
  size?: "sm" | "lg";
}) {
  const trimmed = name.trim();
  const safeSrc = trustedAvatarUrl(src);
  const [failedSrc, setFailedSrc] = useState<string | null>(null);
  const showPhoto = Boolean(safeSrc && failedSrc !== safeSrc);
  return (
    <span
      className={`avatar avatar--${size}${showPhoto ? " avatar--photo" : ""}`}
      data-avatar-tone={avatarTone(name)}
      aria-hidden="true"
    >
      {showPhoto && safeSrc ? (
        <img
          src={safeSrc}
          alt=""
          decoding="async"
          loading="lazy"
          onError={() => setFailedSrc(safeSrc)}
        />
      ) : (
        (Array.from(trimmed)[0]?.toLocaleUpperCase() ?? "?")
      )}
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
