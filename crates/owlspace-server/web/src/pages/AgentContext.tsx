import { useEffect, useId, useState, type KeyboardEvent } from "react";
import { Link, useSearchParams } from "react-router";
import {
  agentContextAuthority,
  contextTab,
  contextTabs,
  type ContextLayer,
  type ContextTab,
} from "../api/agent-context-model";
import { Icon } from "../components/ui";
import { useLocale } from "../i18n/provider";
import {
  agentContextPath,
  type Org,
  type Tenancy,
  type Workspace,
} from "../routes";
import { Instructions } from "./context/Instructions";
import { Memory } from "./context/Memory";
import { Skills } from "./context/Skills";
import { Badge, useWorkbenchLock } from "./context/Workbench";
import { ListPage } from "../components/layout/PageLayout";
import "../styles/agent-context.css";

export function AgentContext({
  org,
  workspace,
  tenancy,
  account,
  layer = "personal",
  onLockChange,
  onDirtyChange,
}: {
  org: Org;
  workspace: Workspace;
  tenancy: Tenancy;
  account: string;
  layer?: ContextLayer;
  onDirtyChange: (_dirty: boolean) => void;
  onLockChange: (_locked: boolean) => void;
}) {
  const { t } = useLocale();
  const [params, setParams] = useSearchParams();
  const requested = contextTab(params.get("tab"));
  const lock = useWorkbenchLock(account, {
    org: org.organization_id,
    ...(layer === "workspace" ? { workspace: workspace.workspace_id } : {}),
  });
  useEffect(() => {
    onLockChange(lock.pending || lock.editing);
  }, [lock.pending, lock.editing, onLockChange]);
  useEffect(() => () => onLockChange(false), [onLockChange]);
  useEffect(() => {
    onDirtyChange(lock.dirty);
  }, [lock.dirty, onDirtyChange]);
  useEffect(() => () => onDirtyChange(false), [onDirtyChange]);
  useEffect(() => {
    if (!lock.dirty && !lock.pending) return;
    const protect = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener("beforeunload", protect);
    return () => window.removeEventListener("beforeunload", protect);
  }, [lock.dirty, lock.pending]);
  const [active, setActive] = useState(requested);
  const [visited, setVisited] = useState<ContextTab[]>([requested]);
  const id = useId();
  const tab = lock.pending || lock.editing ? active : requested;
  useEffect(() => {
    if (lock.pending || lock.editing) return;
    setActive(requested);
    setVisited((tabs) =>
      tabs.includes(requested) ? tabs : [...tabs, requested],
    );
  }, [requested, lock.pending, lock.editing]);
  const { canWrite, workspaceShortcut, organizationShortcut } =
    agentContextAuthority(org, workspace, layer);
  const links: ContextLayer[] =
    layer === "personal"
      ? [
          ...(workspaceShortcut ? ["workspace" as const] : []),
          ...(organizationShortcut ? ["organization" as const] : []),
        ]
      : ["personal"];
  const target = {
    org: org.organization_id,
    account,
    workspace: workspace.workspace_id,
    layer,
  };
  const props = {
    target,
    canWrite,
    workspaceRead: workspace.lifecycle !== "deleted",
    lock,
  };
  function go(next: ContextTab) {
    if (!lock.locked() && next !== tab) {
      const search = new URLSearchParams(params);
      search.set("tab", next);
      setParams(search);
    }
  }
  function keyboard(event: KeyboardEvent, current: ContextTab) {
    const index = contextTabs.indexOf(current);
    const next =
      event.key === "Home"
        ? contextTabs[0]
        : event.key === "End"
          ? contextTabs.at(-1)
          : event.key === "ArrowLeft"
            ? contextTabs[(index + 2) % 3]
            : event.key === "ArrowRight"
              ? contextTabs[(index + 1) % 3]
              : undefined;
    if (!next || lock.locked()) return;
    event.preventDefault();
    go(next);
    document.getElementById(`${id}-${next}`)?.focus();
  }
  const Page = layer === "personal" ? ListPage : "div";
  return (
    <Page className="agent-context">
      <header className="context-header">
        <div className="context-title">
          <h1>
            {t(
              layer === "personal" ? "nav.forAgents" : "settings.agentContext",
            )}
          </h1>
          <Badge>
            {t(layer === "personal" ? "context.personalScope" : layer)}
          </Badge>
        </div>
        <div className="context-actions context-shortcuts">
          {links.map((next) =>
            lock.pending || lock.editing ? (
              <span
                key={next}
                className="button button--quiet button--sm"
                aria-disabled="true"
              >
                <Icon name="settings" />
                {t(`context.open.${next}`)}
              </span>
            ) : (
              <Link
                key={next}
                className="button button--quiet button--sm"
                to={agentContextPath(tenancy, org, workspace, next, tab)}
                onClick={(event) => {
                  if (lock.locked()) event.preventDefault();
                }}
              >
                <Icon name={next === "personal" ? "sliders" : "settings"} />
                {t(`context.open.${next}`)}
              </Link>
            ),
          )}
        </div>
      </header>
      <div
        className="context-tabs"
        role="tablist"
        aria-label={t("settings.agentContext")}
      >
        {contextTabs.map((value) => (
          <button
            key={value}
            id={`${id}-${value}`}
            type="button"
            role="tab"
            aria-selected={tab === value}
            aria-controls={`${id}-${value}-panel`}
            tabIndex={tab === value ? 0 : -1}
            disabled={lock.pending || lock.editing}
            onClick={() => go(value)}
            onKeyDown={(event) => keyboard(event, value)}
          >
            {t(`context.${value}`)}
          </button>
        ))}
      </div>
      {contextTabs.map((value) => (
        <div
          key={value}
          role="tabpanel"
          aria-labelledby={`${id}-${value}`}
          id={`${id}-${value}-panel`}
          hidden={tab !== value}
          tabIndex={0}
        >
          {(visited.includes(value) || tab === value) &&
            (value === "instructions" ? (
              <Instructions
                {...props}
                orgName={org.name}
                workspaceName={workspace.name}
              />
            ) : value === "memory" ? (
              <Memory {...props} />
            ) : (
              <Skills {...props} />
            ))}
        </div>
      ))}
    </Page>
  );
}
