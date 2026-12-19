import { useEffect, useId, useState, type KeyboardEvent } from "react";
import { Link, useLocation, useSearchParams } from "react-router";
import {
  agentContextAuthority,
  contextTab,
  contextTabs,
  type ContextLayer,
  type ContextTarget,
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
import { useWorkbenchLock } from "./context/Workbench";
import { WorkspaceHeading } from "./Workspace";
import "../styles/agent-context.css";

const scopeIcons = {
  personal: "user",
  workspace: "boards",
  organization: "building",
} as const;

export function AgentContext(
  props: {
    org: Org;
    tenancy: Tenancy;
    account: string;
    onDirtyChange: (_dirty: boolean) => void;
    onLockChange: (_locked: boolean) => void;
  } & (
    | { layer: "workspace"; workspace: Workspace; inheritanceWorkspace?: never }
    | {
        layer: "personal" | "organization";
        workspace?: never;
        inheritanceWorkspace?: Workspace | undefined;
      }
  ),
) {
  const { org, tenancy, account, layer, onDirtyChange, onLockChange } = props;
  const workspace = props.workspace ?? props.inheritanceWorkspace;
  const { t } = useLocale();
  const where = useLocation();
  const [params, setParams] = useSearchParams();
  const requested = contextTab(params.get("tab"));
  const target: ContextTarget =
    props.layer === "workspace"
      ? {
          org: org.organization_id,
          account,
          layer: props.layer,
          workspace: props.workspace.workspace_id,
        }
      : { org: org.organization_id, account, layer: props.layer };
  const lock = useWorkbenchLock(
    account,
    target.layer === "workspace"
      ? { org: target.org, workspace: target.workspace }
      : { org: target.org },
  );
  useEffect(() => {
    onLockChange(lock.pending || lock.editing);
  }, [lock.pending, lock.editing, onLockChange]);
  useEffect(() => () => onLockChange(false), [onLockChange]);
  useEffect(() => {
    onDirtyChange(lock.dirty);
  }, [lock.dirty, onDirtyChange]);
  useEffect(() => () => onDirtyChange(false), [onDirtyChange]);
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
  const modules = {
    target,
    canWrite,
    inheritanceWorkspace: props.inheritanceWorkspace,
    lock,
  };
  function go(next: ContextTab) {
    if (!lock.locked() && next !== tab) {
      const search = new URLSearchParams(params);
      search.set("tab", next);
      setParams(search, { state: where.state });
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
  return (
    <div className="agent-context">
      <WorkspaceHeading
        title={t(
          layer === "personal" ? "nav.forAgents" : "settings.agentContext",
        )}
      />
      <div className="context-scope-header">
        <div className="context-scope-identity">
          <span className="context-scope-icon">
            <Icon name={scopeIcons[layer]} />
          </span>
          <div>
            <h2>
              {t(`context.open.${layer}`)} <span aria-hidden="true">·</span>{" "}
              <bdi>{props.workspace?.name ?? org.name}</bdi>
            </h2>
            {layer === "personal" && props.inheritanceWorkspace && (
              <p className="context-muted">
                {t("context.previewWorkspace", {
                  workspace: props.inheritanceWorkspace.name,
                })}
              </p>
            )}
          </div>
        </div>
        {links.length > 0 && (
          <nav
            className="context-actions context-shortcuts"
            aria-label={t("context.otherScopes")}
          >
            {links.map((next) => {
              const to = agentContextPath(tenancy, org, workspace, next, tab);
              if (!to) return null;
              const label = (
                <>
                  <Icon name={scopeIcons[next]} />
                  {t(`context.open.${next}`)}
                </>
              );
              return lock.pending || lock.editing ? (
                <span
                  key={next}
                  className="button button--quiet button--sm"
                  aria-disabled="true"
                >
                  {label}
                </span>
              ) : (
                <Link
                  key={next}
                  className="button button--quiet button--sm"
                  to={to}
                  state={where.state}
                  onClick={(event) => {
                    if (lock.locked()) event.preventDefault();
                  }}
                >
                  {label}
                </Link>
              );
            })}
          </nav>
        )}
      </div>
      <div className="context-tabbar">
        <div
          className="segmented"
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
              <Instructions {...modules} />
            ) : value === "memory" ? (
              <Memory {...modules} />
            ) : (
              <Skills {...modules} />
            ))}
        </div>
      ))}
    </div>
  );
}
