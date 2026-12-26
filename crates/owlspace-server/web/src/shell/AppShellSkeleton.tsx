import { SurfaceSkeleton } from "../components/ui/Loading";

type SkeletonSurface = "board" | "timeline" | "settings" | "list";

export function isShellStartupPath(pathname: string): boolean {
  if (
    pathname === "/login" ||
    pathname === "/signup" ||
    pathname === "/setup" ||
    pathname === "/workspaces" ||
    pathname === "/oauth/consent" ||
    pathname.startsWith("/open/") ||
    pathname.startsWith("/invite/") ||
    pathname.startsWith("/reset-password")
  ) {
    return false;
  }
  return true;
}

export function inferStartupSurface(
  pathname: string,
  search: string,
): SkeletonSurface {
  if (
    pathname === "/account" ||
    pathname === "/credentials" ||
    pathname === "/for-agents" ||
    pathname === "/connectors" ||
    pathname.includes("/settings")
  ) {
    return "settings";
  }
  if (
    pathname.endsWith("/channels") ||
    pathname.includes("/channels/") ||
    pathname.endsWith("/dms") ||
    pathname.includes("/dms/")
  ) {
    return "timeline";
  }
  if (
    pathname === "/inbox" ||
    pathname.endsWith("/inbox") ||
    pathname.endsWith("/agents") ||
    pathname.endsWith("/files") ||
    new URLSearchParams(search).get("scope") === "workspace"
  ) {
    return "list";
  }
  return "board";
}

export function AppShellSkeleton({
  pathname,
  search,
  label,
}: {
  pathname: string;
  search: string;
  label: string;
}) {
  const surface = inferStartupSurface(pathname, search);
  return (
    <div
      className="shell shell--work shell--boot-skeleton"
      data-boot-shell={surface}
    >
      <aside className="sidebar ui-sidebar" aria-hidden="true">
        <div className="sidebar-brand">
          <div className="workspace-switchers shell-boot-switchers">
            <span className="shell-boot-bar shell-boot-bar--org" />
            <span className="shell-boot-bar shell-boot-bar--ws" />
          </div>
        </div>
        <div className="shell-boot-search" />
        <div className="workspace-nav shell-boot-nav">
          {[0, 1, 2, 3, 4, 5].map((index) => (
            <div className="shell-boot-nav-item" key={index}>
              <i className="shell-boot-dot" />
              <span className="shell-boot-bar" />
            </div>
          ))}
        </div>
        <div className="sidebar-bottom">
          <div className="shell-boot-profile">
            <i className="shell-boot-avatar" />
            <span className="shell-boot-bar" />
          </div>
        </div>
      </aside>
      <div className="shell-main">
        <header className="ui-topbar" aria-hidden="true">
          <span className="shell-boot-bar shell-boot-bar--heading" />
        </header>
        <main className="content" id="workspace-content">
          <div className="shell-page">
            <div className="list-page">
              <SurfaceSkeleton kind={surface} label={label} />
            </div>
          </div>
        </main>
      </div>
    </div>
  );
}
