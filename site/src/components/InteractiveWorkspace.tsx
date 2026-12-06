import { useEffect, useRef, useState } from "react";
import type { DemoCardKey, DemoColumn, SiteCopy } from "../i18n/schema";
import { DemoIcon, DemoPerson } from "./DemoVisuals";
import { RotateIcon } from "./Icons";
import {
  AgentBadge,
  AppShell,
  BlockingGate,
  Button,
  Card,
  Column,
  Pill,
  Sidebar,
  TopBar,
} from "./ui/Primitives";
import { StatusIcon } from "./ui/StatusIcon";

const items = {
  report: { id: "OPS-24", owner: "nora" },
  outreach: { id: "MKT-19", owner: "maya" },
  research: { id: "RES-15", owner: "scout", machine: "research-box" },
  release: { id: "PRD-08", owner: "leo" },
  campaign: {
    id: "MKT-21",
    owner: "scribe",
    machine: "studio-laptop",
    file: "campaign-brief.md",
  },
  interviews: { id: "RES-12", owner: "nora", file: "interview-notes.md" },
  planning: { id: "OPS-18", owner: "scribe", machine: "studio-laptop" },
  metrics: { id: "OPS-16", owner: "maya" },
} as const;

const initialColumns: Record<DemoColumn, readonly DemoCardKey[]> = {
  ready: ["report", "outreach"],
  active: ["research", "release"],
  blocked: ["campaign"],
  done: ["interviews", "planning", "metrics"],
};

const detailId = "demo-card-detail";

export function InteractiveWorkspace({ demo }: { demo: SiteCopy["demo"] }) {
  const [selected, setSelected] = useState<DemoCardKey>("campaign");
  const [approved, setApproved] = useState(false);
  const [announcement, setAnnouncement] = useState("");
  const heading = useRef<HTMLHeadingElement>(null);
  const board = useRef<HTMLDivElement>(null);
  const pendingDetailFocus = useRef(false);
  const root = useRef<HTMLElement>(null);
  const [autoplay, setAutoplay] = useState(true);

  // Play the decision loop once the board is on screen, until the visitor
  // interacts. Reduced-motion users get the static board.
  useEffect(() => {
    const section = root.current;
    if (!autoplay || !section) return;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    let timers: number[] = [];
    const clear = () => {
      timers.forEach((timer) => window.clearTimeout(timer));
      timers = [];
    };
    const run = () => {
      clear();
      timers.push(
        window.setTimeout(() => setApproved(true), 2600),
        window.setTimeout(() => {
          setApproved(false);
          run();
        }, 8200),
      );
    };
    const observer = new IntersectionObserver(
      ([entry]) => (entry?.isIntersecting ? run() : clear()),
      { threshold: 0.35 },
    );
    observer.observe(section);
    const stop = () => setAutoplay(false);
    section.addEventListener("pointerdown", stop);
    section.addEventListener("keydown", stop);
    return () => {
      clear();
      observer.disconnect();
      section.removeEventListener("pointerdown", stop);
      section.removeEventListener("keydown", stop);
    };
  }, [autoplay]);

  useEffect(() => {
    if (!pendingDetailFocus.current) return;
    pendingDetailFocus.current = false;
    focusDetail();
  }, [selected, approved]);

  function focusDetail() {
    heading.current?.focus({ preventScroll: true });
    heading.current?.scrollIntoView({ block: "nearest" });
  }
  const columns = approved
    ? {
        ...initialColumns,
        active: [...initialColumns.active, "campaign"] as const,
        blocked: [],
      }
    : initialColumns;
  const activeColumn =
    (Object.keys(columns) as DemoColumn[]).find((column) =>
      columns[column].includes(selected),
    ) ?? "ready";
  const item = items[selected];
  const card = demo.cards[selected];

  function identity(key: DemoCardKey, column: DemoColumn) {
    const { owner } = items[key];
    if (owner === "scribe" || owner === "scout") {
      const state = column === "active" ? "running" : "ready";
      return (
        <AgentBadge
          mark={owner === "scribe" ? "S" : "R"}
          name={owner === "scribe" ? "Scribe" : "Scout"}
          state={state}
          statusLabel={demo.agent[state]}
        />
      );
    }
    return <DemoPerson demo={demo} person={owner} />;
  }

  function selectCard(key: DemoCardKey) {
    const stacked =
      board.current &&
      heading.current &&
      heading.current.getBoundingClientRect().top >
        board.current.getBoundingClientRect().bottom;
    if (stacked && key === selected) focusDetail();
    else if (stacked) pendingDetailFocus.current = true;
    setSelected(key);
  }

  return (
    <section
      className="workspace-demo"
      id="workflow"
      aria-label={demo.name}
      ref={root}
    >
      <AppShell
        sidebar={
          <Sidebar>
            <div className="workspace-name">
              <span className="workspace-mark" aria-hidden="true">
                {demo.workspace.slice(0, 1)}
              </span>
              <strong>{demo.workspace}</strong>
            </div>
            <div className="workspace-shortcuts">
              <span>
                <DemoIcon name="inbox" />
                {demo.inbox}
              </span>
              <span>
                <DemoIcon name="fleet" />
                {demo.fleet}
              </span>
              <span>
                <DemoIcon name="files" />
                {demo.files}
              </span>
            </div>
            <p className="sidebar-label">{demo.boards}</p>
            <div className="workspace-shortcuts">
              <span className="workspace-current">
                <DemoIcon name="board" />
                {demo.board}
              </span>
              <span>
                <DemoIcon name="board" />
                {demo.otherBoard}
              </span>
            </div>
          </Sidebar>
        }
        topBar={
          <TopBar
            context={
              <>
                <DemoIcon name="board" />
                <h2>{demo.board}</h2>
              </>
            }
            actions={
              <>
                {!approved && (
                  <Button
                    className="demo-attention"
                    variant="quiet"
                    onClick={() => selectCard("campaign")}
                  >
                    <StatusIcon kind="blocked" />
                    {demo.gate.cue}
                  </Button>
                )}
                <Button
                  className="demo-reset"
                  variant="quiet"
                  aria-label={demo.reset}
                  onClick={() => {
                    setApproved(false);
                    setSelected("campaign");
                    setAnnouncement(demo.resetMessage);
                    if (board.current) board.current.scrollLeft = 0;
                  }}
                >
                  <RotateIcon className="ui-icon" />
                </Button>
              </>
            }
          />
        }
      >
        <div className="workspace-content">
          <div
            className="workspace-scroll"
            role="region"
            aria-label={demo.board}
            tabIndex={0}
            ref={board}
          >
            <div className="workspace-columns">
              {(Object.keys(columns) as DemoColumn[]).map((column) => (
                <Column
                  key={column}
                  kind={column}
                  title={demo.columns[column]}
                  count={columns[column].length}
                >
                  {columns[column].map((key) => (
                    <Card
                      key={key}
                      identifier={items[key].id}
                      title={demo.cards[key].title}
                      selected={key === selected}
                      gated={column === "blocked"}
                      context={
                        column === "blocked" ? (
                          <>
                            <StatusIcon kind="blocked" />
                            {demo.gate.cue}
                          </>
                        ) : key === "report" ? (
                          <>
                            <DemoIcon name="link" />
                            {demo.dependency}{" "}
                            <bdi className="ui-id" dir="ltr">
                              {items.research.id}
                            </bdi>
                          </>
                        ) : undefined
                      }
                      onSelect={() => selectCard(key)}
                      detailId={detailId}
                    >
                      {identity(key, column)}
                    </Card>
                  ))}
                  {columns[column].length === 0 && (
                    <p className="column-empty">{demo.gate.empty}</p>
                  )}
                </Column>
              ))}
            </div>
          </div>
          <aside
            className="workspace-detail"
            id={detailId}
            aria-label={demo.details}
          >
            <div className="detail-meta">
              <bdi dir="ltr" className="ui-id">
                {item.id}
              </bdi>
              <span>
                <StatusIcon kind={activeColumn} />
                {demo.columns[activeColumn]}
              </span>
            </div>
            <h3 ref={heading} tabIndex={-1}>
              {card.title}
            </h3>
            {activeColumn === "blocked" ? (
              <BlockingGate
                label={demo.gate.label}
                question={demo.gate.question}
                action={
                  <Button
                    variant="decision"
                    onClick={() => {
                      pendingDetailFocus.current = true;
                      setApproved(true);
                      setAnnouncement(
                        `${demo.gate.approved} ${demo.gate.pickedUp}`,
                      );
                    }}
                  >
                    {demo.gate.approve}
                  </Button>
                }
              >
                <DemoPerson demo={demo} person="maya" />
              </BlockingGate>
            ) : (
              <p className="detail-body">{card.text}</p>
            )}
            <dl className="detail-fields">
              <div>
                <dt>{demo.owner}</dt>
                <dd>{identity(selected, activeColumn)}</dd>
              </div>
              {selected === "report" && (
                <div>
                  <dt>{demo.dependency}</dt>
                  <dd>
                    <Pill>
                      <bdi dir="ltr" className="ui-id">
                        {items.research.id}
                      </bdi>
                    </Pill>
                  </dd>
                </div>
              )}
              {"machine" in item && (
                <div>
                  <dt>{demo.machine}</dt>
                  <dd>
                    <bdi dir="ltr" className="ui-id">
                      {item.machine}
                    </bdi>
                  </dd>
                </div>
              )}
              {"file" in item && (
                <div>
                  <dt>{demo.file}</dt>
                  <dd>
                    <bdi dir="ltr" className="ui-id">
                      {item.file}
                    </bdi>
                  </dd>
                </div>
              )}
            </dl>
            {selected === "campaign" && approved && (
              <ol className="detail-activity">
                <li>
                  <StatusIcon kind="ready" />
                  {demo.gate.approved}
                </li>
                <li>
                  <StatusIcon kind="active" />
                  {demo.gate.pickedUp}
                </li>
              </ol>
            )}
          </aside>
          <p className="sr-only" role="status">
            {announcement}
          </p>
        </div>
      </AppShell>
    </section>
  );
}
