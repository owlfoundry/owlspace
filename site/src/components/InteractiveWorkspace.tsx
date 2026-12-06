import { useState } from "react";
import type { DemoCardCopy, SiteCopy } from "../i18n/schema";
import { RotateIcon, StatusIcon, type StatusKind } from "./Icons";

type CardKey = "donePrereq" | "activeBuild" | "blockedGate" | "readyNext";
type DemoTab = "board" | "fleet" | "fallback";

interface InteractiveWorkspaceProps {
  demo: SiteCopy["demo"];
}

function PrincipalBadge({
  owner,
  kind,
  running = false,
}: {
  owner: string;
  kind: "human" | "agent";
  running?: boolean;
}) {
  if (kind === "human") {
    return (
      <span className="inline-flex items-center gap-1.5 text-[11px] text-owl-muted">
        <span className="inline-flex h-4 w-4 items-center justify-center rounded-full border border-owl-border-strong bg-owl-surface-raised font-mono text-[9px] font-semibold text-owl-ink">
          {owner.slice(0, 1).toUpperCase()}
        </span>
        <span className="truncate">{owner}</span>
      </span>
    );
  }

  return (
    <span className="inline-flex items-center gap-1.5 rounded-md border border-owl-border bg-owl-sidebar px-1.5 py-0.5 text-[11px] text-owl-muted">
      <span
        className={`h-1.5 w-1.5 rounded-full ${
          running ? "owl-agent-pulse bg-owl-accent" : "bg-owl-success"
        }`}
      />
      <span className="truncate font-medium text-owl-ink">{owner}</span>
    </span>
  );
}

export function InteractiveWorkspace({ demo }: InteractiveWorkspaceProps) {
  const [activeTab, setActiveTab] = useState<DemoTab>("board");
  const [gateResolved, setGateResolved] = useState(false);
  const [selectedKey, setSelectedKey] = useState<CardKey>("blockedGate");

  const cardStatus = (key: CardKey): StatusKind => {
    if (key === "donePrereq") return "done";
    if (key === "activeBuild") return "active";
    if (key === "blockedGate") return gateResolved ? "active" : "blocked";
    return "ready";
  };

  const columns: { kind: StatusKind; title: string; keys: CardKey[] }[] = [
    {
      kind: "ready",
      title: demo.columns.ready,
      keys: ["readyNext"],
    },
    {
      kind: "active",
      title: demo.columns.active,
      keys: gateResolved ? ["activeBuild", "blockedGate"] : ["activeBuild"],
    },
    {
      kind: "blocked",
      title: demo.columns.blocked,
      keys: gateResolved ? [] : ["blockedGate"],
    },
    {
      kind: "done",
      title: demo.columns.done,
      keys: ["donePrereq"],
    },
  ];

  const selectedCard: DemoCardCopy = demo.cards[selectedKey];
  const selectedStatus = cardStatus(selectedKey);

  const handleApproveGate = () => {
    setGateResolved(true);
    setSelectedKey("blockedGate");
  };

  const handleReset = () => {
    setGateResolved(false);
    setSelectedKey("blockedGate");
    setActiveTab("board");
  };

  return (
    <div className="owl-panel overflow-hidden rounded-[14px]">
      {/* Window / App Top Command Bar */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-owl-border bg-owl-sidebar px-4 py-2.5">
        <div className="flex items-center gap-3">
          <div className="flex items-center gap-1.5" aria-hidden="true">
            <span className="h-2.5 w-2.5 rounded-full bg-owl-border-strong" />
            <span className="h-2.5 w-2.5 rounded-full bg-owl-border-strong" />
            <span className="h-2.5 w-2.5 rounded-full bg-owl-border-strong" />
          </div>
          <span className="font-mono text-xs text-owl-muted">
            {demo.workspacePath}
          </span>
          <span className="hidden items-center gap-1.5 rounded-full border border-owl-accent-border bg-owl-accent-soft px-2 py-0.5 font-mono text-[10px] font-medium text-owl-accent sm:inline-flex">
            <span className="owl-agent-pulse h-1.5 w-1.5 rounded-full bg-owl-accent" />
            {gateResolved ? "macbook-pro · 2 active" : "macbook-pro · 1 active"}
          </span>
        </div>

        <div className="flex items-center gap-1.5">
          <div
            role="tablist"
            className="inline-flex rounded-md border border-owl-border bg-owl-canvas p-0.5"
          >
            {(
              [
                ["board", demo.tabBoard],
                ["fleet", demo.tabFleet],
                ["fallback", demo.tabFallback],
              ] as const
            ).map(([tabId, label]) => (
              <button
                key={tabId}
                type="button"
                role="tab"
                aria-selected={activeTab === tabId}
                onClick={() => setActiveTab(tabId)}
                className={`rounded px-2.5 py-1 text-xs font-medium transition-colors duration-150 ${
                  activeTab === tabId
                    ? "bg-owl-surface-raised text-owl-ink"
                    : "text-owl-muted hover:text-owl-ink"
                }`}
              >
                {label}
              </button>
            ))}
          </div>

          {gateResolved && (
            <button
              type="button"
              onClick={handleReset}
              className="inline-flex items-center gap-1 rounded-md border border-owl-border bg-owl-surface px-2 py-1 text-xs text-owl-muted transition-colors duration-150 hover:border-owl-border-strong hover:text-owl-ink"
            >
              <RotateIcon className="h-3 w-3" />
              <span>{demo.resetButton}</span>
            </button>
          )}
        </div>
      </div>

      {/* Subtle Interactive Hint Strip */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-owl-border bg-owl-canvas/60 px-4 py-1.5 text-[11px] text-owl-subtle">
        <span>{demo.hintText}</span>
        <span className="font-mono text-[10px] text-owl-subtle">
          Cmd+K · C · S · A
        </span>
      </div>

      {/* Tab 1: Interactive Board + Card Inspector */}
      {activeTab === "board" && (
        <div className="grid grid-cols-1 lg:grid-cols-12">
          <div className="grid grid-cols-1 gap-3 p-4 sm:grid-cols-2 lg:col-span-8 lg:border-r lg:border-owl-border">
            {columns.map((col) => (
              <div
                key={col.kind}
                className="flex flex-col rounded-lg border border-owl-border bg-owl-sidebar/60 p-2.5"
              >
                <div className="mb-2.5 flex items-center justify-between px-1">
                  <div className="flex items-center gap-1.5 text-xs font-medium text-owl-ink">
                    <StatusIcon kind={col.kind} />
                    <span>{col.title}</span>
                  </div>
                  <span className="owl-tabular font-mono text-[11px] text-owl-subtle">
                    {col.keys.length}
                  </span>
                </div>

                <div className="flex flex-1 flex-col gap-2">
                  {col.keys.length === 0 ? (
                    <div className="flex flex-1 items-center justify-center rounded-md border border-dashed border-owl-border px-3 py-6 text-center font-mono text-[11px] text-owl-subtle">
                      0
                    </div>
                  ) : (
                    col.keys.map((cardKey) => {
                      const card = demo.cards[cardKey];
                      const status = cardStatus(cardKey);
                      const isSelected = selectedKey === cardKey;
                      const isGated = status === "blocked";
                      const isRunning =
                        status === "active" && card.ownerKind === "agent";

                      return (
                        <div
                          key={card.id}
                          className={`rounded-lg border text-left transition-colors duration-150 ${
                            isGated
                              ? "border-owl-warning-border border-l-2 border-l-owl-warning bg-owl-warning-soft"
                              : isSelected
                                ? "border-owl-accent-border bg-owl-surface-raised"
                                : "border-owl-border bg-owl-surface hover:border-owl-border-strong hover:bg-owl-surface-hover"
                          }`}
                        >
                          <button
                            type="button"
                            onClick={() => setSelectedKey(cardKey)}
                            className="block w-full p-3 text-left"
                          >
                            <div className="mb-1.5 flex items-center justify-between gap-2">
                              <span className="font-mono text-[11px] font-medium text-owl-subtle">
                                {card.id}
                              </span>
                              <StatusIcon kind={status} />
                            </div>
                            <p className="text-[13px] leading-snug font-medium text-owl-ink">
                              {card.title}
                            </p>
                            <div className="mt-2.5 flex flex-wrap items-center justify-between gap-2">
                              <PrincipalBadge
                                owner={card.owner}
                                kind={card.ownerKind}
                                running={isRunning}
                              />
                              {card.dependencyLabel && (
                                <span className="rounded border border-owl-border bg-owl-canvas px-1.5 py-0.5 font-mono text-[10px] text-owl-subtle">
                                  {card.dependencyLabel}
                                </span>
                              )}
                            </div>
                          </button>

                          {isGated && (
                            <div className="flex items-center justify-between gap-2 border-t border-owl-warning-border px-3 py-2">
                              <span className="text-[11px] font-medium text-owl-warning">
                                {demo.gateBannerTitle}
                              </span>
                              <button
                                type="button"
                                onClick={handleApproveGate}
                                className="shrink-0 rounded-md bg-owl-accent px-2.5 py-1 text-[11px] font-semibold text-owl-accent-ink transition-colors duration-150 hover:bg-owl-accent-hover"
                              >
                                {demo.gateApproveAction}
                              </button>
                            </div>
                          )}
                        </div>
                      );
                    })
                  )}
                </div>
              </div>
            ))}
          </div>

          {/* Right Card Inspector */}
          <div className="flex flex-col justify-between bg-owl-sidebar/40 p-4 lg:col-span-4">
            <div className="space-y-4">
              <div className="flex items-center justify-between border-b border-owl-border pb-3">
                <div className="flex items-center gap-2">
                  <StatusIcon kind={selectedStatus} />
                  <span className="font-mono text-xs font-medium text-owl-ink">
                    {selectedCard.id}
                  </span>
                </div>
                <span className="text-[11px] font-medium text-owl-subtle">
                  {demo.inspectorTitle}
                </span>
              </div>

              <h3 className="text-sm leading-snug font-semibold text-owl-ink">
                {selectedCard.title}
              </h3>

              {selectedStatus === "blocked" && selectedCard.gatePrompt && (
                <div className="rounded-lg border border-owl-warning-border bg-owl-warning-soft p-3">
                  <p className="text-xs font-medium text-owl-warning">
                    {demo.gateBannerTitle}
                  </p>
                  <p className="mt-1 font-mono text-[11px] leading-relaxed text-owl-ink">
                    {selectedCard.gatePrompt}
                  </p>
                  <button
                    type="button"
                    onClick={handleApproveGate}
                    className="mt-2.5 inline-flex items-center rounded-md bg-owl-accent px-3 py-1.5 text-xs font-semibold text-owl-accent-ink transition-colors duration-150 hover:bg-owl-accent-hover"
                  >
                    {demo.gateApproveAction}
                  </button>
                </div>
              )}

              <dl className="space-y-2.5 text-xs">
                <div className="flex items-center justify-between gap-2">
                  <dt className="text-owl-subtle">{demo.ownerLabel}</dt>
                  <dd>
                    <PrincipalBadge
                      owner={selectedCard.owner}
                      kind={selectedCard.ownerKind}
                      running={
                        selectedStatus === "active" &&
                        selectedCard.ownerKind === "agent"
                      }
                    />
                  </dd>
                </div>
                {selectedCard.machine && (
                  <div className="flex items-center justify-between gap-2">
                    <dt className="text-owl-subtle">{demo.machineLabel}</dt>
                    <dd className="font-mono text-[11px] text-owl-muted">
                      {selectedCard.machine}
                    </dd>
                  </div>
                )}
                {selectedCard.artifact && (
                  <div className="space-y-1">
                    <dt className="text-owl-subtle">{demo.artifactLabel}</dt>
                    <dd className="truncate rounded border border-owl-border bg-owl-canvas px-2 py-1 font-mono text-[11px] text-owl-accent">
                      {selectedCard.artifact}
                    </dd>
                  </div>
                )}
              </dl>

              <div className="space-y-1.5 border-t border-owl-border pt-3">
                <p className="text-[11px] font-medium text-owl-subtle">
                  {demo.handoffLabel}
                </p>
                <p className="text-xs leading-relaxed text-owl-muted">
                  {selectedCard.handoff}
                </p>
              </div>
            </div>

            {/* Compact Append-Only Activity Stream */}
            <div
              className="mt-4 border-t border-owl-border pt-3"
              aria-live="polite"
            >
              <p className="mb-2 text-[11px] font-medium text-owl-subtle">
                {demo.activityLabel}
              </p>
              <ul className="space-y-1.5 font-mono text-[11px] text-owl-muted">
                <li className="flex items-start gap-2">
                  <span className="mt-1 h-1.5 w-1.5 shrink-0 rounded-full bg-owl-success" />
                  <span>OPS-138 -&gt; done · rev 4</span>
                </li>
                {gateResolved && (
                  <>
                    <li className="flex items-start gap-2 text-owl-ink">
                      <span className="mt-1 h-1.5 w-1.5 shrink-0 rounded-full bg-owl-warning" />
                      <span>{demo.gateResolvedLog}</span>
                    </li>
                    <li className="flex items-start gap-2 text-owl-accent">
                      <span className="mt-1 h-1.5 w-1.5 shrink-0 rounded-full bg-owl-accent" />
                      <span>{demo.agentWokeLog}</span>
                    </li>
                  </>
                )}
              </ul>
            </div>
          </div>
        </div>
      )}

      {/* Tab 2: Fleet View */}
      {activeTab === "fleet" && (
        <div className="p-4 sm:p-5">
          <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
            {demo.fleetMachines.map((machine) => (
              <div
                key={machine.name}
                className="rounded-lg border border-owl-border bg-owl-sidebar/70 p-4"
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <span
                      className={`h-2 w-2 rounded-full ${
                        machine.name === "macbook-pro"
                          ? "owl-agent-pulse bg-owl-accent"
                          : "bg-owl-success"
                      }`}
                    />
                    <span className="font-mono text-xs font-semibold text-owl-ink">
                      {machine.name}
                    </span>
                  </div>
                  <span className="owl-tabular font-mono text-[11px] text-owl-subtle">
                    {machine.latency}
                  </span>
                </div>
                <p className="mt-2 font-mono text-[11px] text-owl-accent">
                  {machine.status}
                </p>
                <dl className="mt-3 space-y-1.5 border-t border-owl-border pt-3 text-xs">
                  <div className="flex justify-between gap-2">
                    <dt className="text-owl-subtle">kind</dt>
                    <dd className="font-mono text-[11px] text-owl-muted">
                      {machine.kind}
                    </dd>
                  </div>
                  <div className="flex justify-between gap-2">
                    <dt className="text-owl-subtle">agents</dt>
                    <dd className="text-right text-[11px] text-owl-ink">
                      {machine.agents}
                    </dd>
                  </div>
                  <div className="flex justify-between gap-2">
                    <dt className="text-owl-subtle">workspaces</dt>
                    <dd className="font-mono text-[11px] text-owl-muted">
                      {machine.workspaces}
                    </dd>
                  </div>
                </dl>
              </div>
            ))}
          </div>
        </div>
      )}

      {/* Tab 3: Ordered Candidate Fallback */}
      {activeTab === "fallback" && (
        <div className="p-4 sm:p-5">
          <div className="mb-4 max-w-2xl">
            <h3 className="text-sm font-semibold text-owl-ink">
              {demo.fallbackTitle}
            </h3>
            <p className="mt-1 text-xs leading-relaxed text-owl-muted">
              {demo.fallbackSubtitle}
            </p>
          </div>
          <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
            {demo.fallbackSteps.map((step, idx) => (
              <div
                key={step.rank}
                className={`rounded-lg border p-4 ${
                  idx === 1
                    ? "border-owl-accent-border bg-owl-accent-soft"
                    : "border-owl-border bg-owl-sidebar/70"
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="font-mono text-xs font-semibold text-owl-subtle">
                    {step.rank}
                  </span>
                  <span
                    className={`rounded px-1.5 py-0.5 font-mono text-[10px] font-medium ${
                      idx === 1
                        ? "bg-owl-accent text-owl-accent-ink"
                        : "border border-owl-border bg-owl-canvas text-owl-muted"
                    }`}
                  >
                    {step.status}
                  </span>
                </div>
                <p className="mt-2.5 text-sm font-semibold text-owl-ink">
                  {step.name}
                </p>
                <p className="text-xs text-owl-subtle">{step.role}</p>
                <p className="mt-2.5 border-t border-owl-border pt-2.5 text-xs leading-relaxed text-owl-muted">
                  {step.note}
                </p>
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
