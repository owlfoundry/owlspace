import {
  useEffect,
  useLayoutEffect,
  useReducer,
  useRef,
  useState,
} from "react";
import type { DemoCardKey, DemoColumn, SiteCopy } from "../i18n/schema";
import { DemoAgent } from "./DemoAgent";
import { DemoIcon, DemoPerson } from "./DemoVisuals";
import { RotateIcon } from "./Icons";
import { RuntimeDock } from "./RuntimeDock";
import {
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
import {
  initialScenario,
  scenarioAgent,
  scenarioColumns,
  scenarioReducer,
  steps,
  type ScenarioAction,
} from "./workspace-demo";

const items = {
  report: { id: "OPS-24", owner: "nora" },
  outreach: { id: "MKT-19", owner: "maya" },
  research: {
    id: "RES-15",
    owner: "scout",
    machine: "research-box",
    file: "interview-notes.md",
  },
  campaign: {
    id: "MKT-21",
    owner: "scribe",
    machine: "studio-laptop",
    file: "campaign-brief.md",
  },
  interviews: { id: "RES-12", owner: "nora", file: "interview-notes.md" },
} as const;

const detailId = "demo-card-detail";
const motionQuery = "(prefers-reduced-motion: reduce)";
const delay = [800, 2850, 2700, 3150];
const researchHandoffDelay = 700;
const flightId = "owl-card-flight";

export function InteractiveWorkspace({ demo }: { demo: SiteCopy["demo"] }) {
  const [state, dispatch] = useReducer(scenarioReducer, initialScenario);
  const { step, playing, selected, pressing, researchDone, outreachAssigned } =
    state;
  const [visible, setVisible] = useState(false);
  const [reduced, setReduced] = useState(false);
  const root = useRef<HTMLElement>(null);
  const board = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const cursor = useRef<HTMLSpanElement>(null);
  const cursorPoint = useRef<{ x: number; y: number } | null>(null);
  const pendingFocus = useRef(false);
  const revealCard = useRef(false);
  const rects = useRef(new Map<string, DOMRect>());
  const [announcement, setAnnouncement] = useState("");
  const columns = scenarioColumns(state);
  const activeColumn = (Object.keys(columns) as DemoColumn[]).find((key) =>
    columns[key].includes(selected),
  )!;
  const item = items[selected];
  const copy = demo.preview;
  const caption =
    step === 3 && !researchDone
      ? copy.resumed
      : step
        ? copy.beats[step - 1]
        : copy.start;
  const playingMotion = playing && !reduced;
  const cursorTarget =
    visible && playingMotion
      ? step === 0
        ? "pickup"
        : step === 2 && selected === "campaign"
          ? "approve"
          : null
      : null;

  function apply(action: ScenarioAction) {
    if (action.type === "pause") {
      dispatch(action);
      return;
    }
    if (
      ["tick", "jump", "approve", "assign", "finish", "reset"].includes(
        action.type,
      )
    ) {
      revealCard.current = true;
      if (!window.matchMedia(motionQuery).matches) {
        for (const card of board.current?.querySelectorAll<HTMLElement>(
          "[data-demo-card]",
        ) ?? []) {
          if (card.dataset.demoCard)
            rects.current.set(
              card.dataset.demoCard,
              card.getBoundingClientRect(),
            );
        }
      }
    }
    dispatch(action);
  }

  useEffect(() => {
    const media = window.matchMedia(motionQuery);
    const update = () => {
      setReduced(media.matches);
      if (media.matches) dispatch({ type: "pause" });
    };
    update();
    media.addEventListener("change", update);
    const observer = new IntersectionObserver(
      ([entry]) => {
        setVisible(Boolean(entry?.isIntersecting));
      },
      { threshold: 0.18 },
    );
    if (board.current) observer.observe(board.current);
    return () => {
      media.removeEventListener("change", update);
      observer.disconnect();
    };
  }, []);

  useEffect(() => {
    if (!visible || !playingMotion || window.matchMedia(motionQuery).matches)
      return;
    const timer = window.setTimeout(
      () => apply({ type: "tick" }),
      pressing
        ? 320
        : step === 3 && !researchDone
          ? researchHandoffDelay
          : delay[step],
    );
    return () => window.clearTimeout(timer);
  }, [visible, playingMotion, pressing, step, researchDone]);

  useLayoutEffect(() => {
    const scroll = board.current;
    if (!scroll) return;
    const previous = rects.current;
    rects.current = new Map();
    const cards = [...scroll.querySelectorAll<HTMLElement>("[data-demo-card]")];
    // Key by Card ID across React's per-column remounts. Read every Last rect
    // before starting any transform; measure First at the actual rendered position.
    const moves = cards.flatMap((card) => {
      if (window.matchMedia(motionQuery).matches) return [];
      const before = previous.get(card.dataset.demoCard ?? "");
      if (!before) return [];
      card
        .getAnimations()
        .find((animation) => animation.id === flightId)
        ?.cancel();
      const after = card.getBoundingClientRect();
      const x = before.left - after.left;
      const y = before.top - after.top;
      return Math.abs(x) + Math.abs(y) > 1 ? [{ card, x, y }] : [];
    });
    for (const { card, x, y } of moves) {
      card.animate(
        [
          { transform: `translate3d(${x}px, ${y}px, 0)` },
          { transform: "translate3d(0, 0, 0)" },
        ],
        { id: flightId, duration: 420, easing: "cubic-bezier(0.2, 0, 0, 1)" },
      );
    }
    if (revealCard.current) {
      revealCard.current = false;
      const card = cards.find((el) => el.dataset.demoCard === selected);
      const track = card?.parentElement;
      if (track && scroll.scrollWidth > scroll.clientWidth) {
        const lane = track.getBoundingClientRect();
        const viewport = scroll.getBoundingClientRect();
        const left =
          lane.left < viewport.left
            ? lane.left - viewport.left - 12
            : lane.right > viewport.right
              ? lane.right - viewport.right + 12
              : 0;
        if (left)
          scroll.scrollBy({
            left,
            behavior: previous.size && step !== 0 ? "smooth" : "instant",
          });
      }
    }
    if (pendingFocus.current) {
      pendingFocus.current = false;
      focusDetail();
    }
  }, [state, selected, step]);

  useLayoutEffect(() => {
    const pointer = cursor.current;
    const surface = root.current;
    if (
      !pointer ||
      !surface ||
      !cursorTarget ||
      window.matchMedia(motionQuery).matches
    )
      return;
    const target = surface.querySelector<HTMLElement>(
      cursorTarget === "pickup"
        ? '[data-demo-card="campaign"] button'
        : ".demo-approve",
    );
    if (!target) return;

    let motion: Animation | undefined;
    function move(animate: boolean) {
      if (!pointer || !surface || !target) return;
      const frame = surface.getBoundingClientRect();
      const rect = target.getBoundingClientRect();
      const x =
        rect.left -
        frame.left +
        rect.width * (surface.matches(":dir(rtl)") ? 0.36 : 0.64);
      const y = rect.top - frame.top + rect.height * 0.56;
      const from = cursorPoint.current ?? { x: x + 32, y: y + 26 };
      const to = `translate3d(${x}px, ${y}px, 0)`;
      motion?.cancel();
      motion = pointer.animate(
        animate
          ? [
              { transform: `translate3d(${from.x}px, ${from.y}px, 0)` },
              { transform: to },
            ]
          : [{ transform: to }],
        {
          id: "owl-demo-pointer",
          duration: animate ? 420 : 0,
          easing: "cubic-bezier(0.2, 0, 0, 1)",
          fill: "forwards",
        },
      );
      cursorPoint.current = { x, y };
    }
    const resize = () => move(false);
    move(true);
    window.addEventListener("resize", resize);
    return () => {
      motion?.cancel();
      window.removeEventListener("resize", resize);
    };
  }, [cursorTarget]);

  useEffect(() => {
    if (!reduced) return;
    for (const animation of root.current?.getAnimations({ subtree: true }) ??
      []) {
      if (animation.id === flightId) animation.cancel();
    }
  }, [reduced]);

  function focusDetail() {
    heading.current?.focus({ preventScroll: true });
    heading.current?.scrollIntoView({ block: "nearest" });
  }

  function selectCard(key: DemoCardKey) {
    const stacked =
      board.current &&
      heading.current &&
      heading.current.getBoundingClientRect().top >
        board.current.getBoundingClientRect().bottom;
    if (stacked && key === selected) focusDetail();
    else if (stacked) pendingFocus.current = true;
    apply({ type: "select", card: key });
  }

  function identity(key: DemoCardKey, column: DemoColumn) {
    const agent = scenarioAgent(state, key);
    const { owner } = items[key];
    return agent ? (
      <DemoAgent
        demo={demo}
        agent={agent}
        state={column === "active" ? "running" : "ready"}
      />
    ) : (
      <DemoPerson
        demo={demo}
        person={owner === "scout" || owner === "scribe" ? "maya" : owner}
      />
    );
  }

  function act(type: "approve" | "finish" | "assign", message: string) {
    pendingFocus.current = true;
    setAnnouncement(message);
    apply({ type });
  }

  return (
    <section
      className="workspace-demo"
      id="workflow"
      aria-label={demo.name}
      ref={root}
      onPointerDownCapture={(event) => {
        if (!(
          event.target instanceof Element &&
          event.target.closest(".scenario-toggle")
        ))
          apply({ type: "pause" });
      }}
      onKeyDownCapture={(event) => {
        if (!(
          event.target instanceof Element &&
          event.target.closest(".scenario-toggle") &&
          (event.key === "Enter" || event.key === " ")
        ))
          apply({ type: "pause" });
      }}
      onFocusCapture={(event) => {
        if (!event.target.closest(".scenario-toggle")) apply({ type: "pause" });
      }}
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
                {step === 2 && (
                  <bdi className="inbox-count" dir="ltr">
                    1
                  </bdi>
                )}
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
          <>
            <TopBar
              context={
                <>
                  <DemoIcon name="board" />
                  <h2>{demo.board}</h2>
                </>
              }
              actions={
                step === 2 && (
                  <Button
                    className="demo-attention"
                    variant="quiet"
                    onClick={() => selectCard("campaign")}
                  >
                    <StatusIcon kind="blocked" />
                    {demo.gate.cue}
                  </Button>
                )
              }
            />
            <div className="scenario-bar" data-beat={step}>
              <div
                className="scenario-steps"
                role="group"
                aria-label={copy.scenario}
              >
                {steps.map((beat) => (
                  <button
                    key={beat}
                    type="button"
                    aria-pressed={step === beat}
                    aria-label={`${beat}. ${copy.beats[beat - 1]}`}
                    onClick={() => apply({ type: "jump", step: beat })}
                  >
                    {beat}
                  </button>
                ))}
              </div>
              <span className="scenario-beat">{caption}</span>
              <div className="scenario-actions">
                <span className="scenario-mode" data-playing={playingMotion}>
                  {playingMotion ? copy.playing : copy.interactive}
                </span>
                {!reduced && (
                  <Button
                    className="scenario-toggle"
                    variant="quiet"
                    onClick={() =>
                      apply({ type: playingMotion ? "pause" : "resume" })
                    }
                  >
                    {playingMotion ? copy.pause : copy.resume}
                  </Button>
                )}
                <Button
                  className="demo-reset"
                  variant="quiet"
                  onClick={() => {
                    apply({ type: "reset" });
                    setAnnouncement(demo.resetMessage);
                  }}
                >
                  <RotateIcon className="ui-icon" />
                  {demo.reset}
                </Button>
              </div>
            </div>
          </>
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
                    <div
                      className="demo-card"
                      key={key}
                      data-demo-card={key}
                      data-unlocked={key === "report" && researchDone}
                      data-running-agent={
                        column === "active" &&
                        Boolean(scenarioAgent(state, key))
                      }
                    >
                      <Card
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
                            researchDone ? (
                              <>
                                <StatusIcon kind="ready" />
                                {copy.unlocked}
                              </>
                            ) : (
                              <>
                                <DemoIcon name="link" />
                                {demo.dependency}{" "}
                                <bdi className="ui-id" dir="ltr">
                                  {items.research.id}
                                </bdi>
                              </>
                            )
                          ) : key === "research" && researchDone ? (
                            <>
                              <DemoIcon name="file" />
                              <bdi className="ui-id" dir="ltr">
                                interview-notes.md v2
                              </bdi>
                            </>
                          ) : undefined
                        }
                        onSelect={() => selectCard(key)}
                        detailId={detailId}
                      >
                        {identity(key, column)}
                      </Card>
                    </div>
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
              {demo.cards[selected].title}
            </h3>
            {activeColumn === "blocked" ? (
              <BlockingGate
                label={demo.gate.label}
                question={demo.gate.question}
                action={
                  <Button
                    className="demo-approve"
                    variant="decision"
                    data-pressing={pressing}
                    onClick={() =>
                      act(
                        "approve",
                        `${demo.gate.approved} ${demo.gate.pickedUp}`,
                      )
                    }
                  >
                    {demo.gate.approve}
                  </Button>
                }
              >
                <DemoPerson demo={demo} person="maya" />
              </BlockingGate>
            ) : (
              <p className="detail-body">
                {researchDone && selected === "research"
                  ? copy.researchHandoff
                  : researchDone && selected === "report"
                    ? copy.reportUnlocked
                    : demo.cards[selected].text}
              </p>
            )}
            <dl className="detail-fields">
              <div>
                <dt>{demo.owner}</dt>
                <dd>{identity(selected, activeColumn)}</dd>
              </div>
              {selected === "report" && (
                <div>
                  <dt>{researchDone ? copy.unlocked : demo.dependency}</dt>
                  <dd>
                    <Pill>
                      <bdi dir="ltr" className="ui-id">
                        {items.research.id}
                      </bdi>
                    </Pill>
                  </dd>
                </div>
              )}
              {(("machine" in item && (selected !== "campaign" || step > 0)) ||
                (selected === "outreach" && outreachAssigned)) && (
                <div>
                  <dt>{demo.machine}</dt>
                  <dd>
                    <bdi dir="ltr" className="ui-id">
                      {"machine" in item ? item.machine : "studio-laptop"}
                    </bdi>
                  </dd>
                </div>
              )}
              {"file" in item && (selected !== "research" || researchDone) && (
                <div>
                  <dt>{selected === "research" ? copy.pinned : demo.file}</dt>
                  <dd>
                    <bdi dir="ltr" className="ui-id">
                      {item.file}
                      {selected === "research" && " v2"}
                    </bdi>
                  </dd>
                </div>
              )}
            </dl>
            {selected === "campaign" && (step === 1 || step >= 3) && (
              <ol
                className="detail-activity"
                key={step === 1 ? "claim" : "approval"}
              >
                <li>
                  <StatusIcon kind="ready" />
                  {step === 1 ? copy.assigned : demo.gate.approved}
                </li>
                <li>
                  <StatusIcon kind="active" />
                  {demo.gate.pickedUp}
                </li>
              </ol>
            )}
            {selected === "research" &&
              (researchDone ? (
                <p className="detail-activity">
                  <span>
                    <bdi dir="ltr">OPS-24</bdi> · {copy.unlocked}
                  </span>
                </p>
              ) : (
                <Button
                  className="detail-action"
                  onClick={() =>
                    act(
                      "finish",
                      `${demo.columns.done}. OPS-24: ${copy.unlocked}`,
                    )
                  }
                >
                  {copy.finish}
                </Button>
              ))}
            {selected === "outreach" && !outreachAssigned && (
              <Button
                className="detail-action"
                onClick={() => act("assign", copy.outreachAssigned)}
              >
                {copy.assign} <bdi dir="ltr">Scribe</bdi>
              </Button>
            )}
          </aside>
          <p className="sr-only" role="status">
            {announcement}
          </p>
        </div>
      </AppShell>
      <RuntimeDock
        demo={demo}
        state={state}
        onSelect={selectCard}
        detailId={detailId}
      />
      <div
        className="demo-pointer-overlay"
        aria-hidden="true"
        data-target={cursorTarget ?? undefined}
        data-click={
          cursorTarget === "pickup" || (cursorTarget === "approve" && pressing)
        }
      >
        <span className="demo-pointer" ref={cursor}>
          <span className="demo-pointer-ring" />
          <svg width="22" height="24" viewBox="0 0 22 24" focusable="false">
            <path d="M2 2v17l4.4-4.1 3.3 6.7 2.8-1.5-3.2-6.3h6.5z" />
          </svg>
        </span>
      </div>
    </section>
  );
}
