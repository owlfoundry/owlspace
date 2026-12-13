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
}: {
  name: string;
  image?: string;
  status: "online" | "busy" | "offline" | "unknown";
}) {
  return (
    <span className="agent-badge" role="img" aria-label={`${name}: ${status}`}>
      {image ? <img src={image} alt="" /> : Array.from(name)[0]}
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
