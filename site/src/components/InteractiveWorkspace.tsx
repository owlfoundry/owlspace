import {
  useEffect,
  useLayoutEffect,
  useReducer,
  useRef,
  useState,
} from "react";
import type { DemoCardKey, DemoColumn, SiteCopy } from "../i18n/schema";
import { DemoAgent } from "./DemoAgent";
import {
  DemoCardMeta,
  DemoIcon,
  DemoPerson,
  DemoPriority,
} from "./DemoVisuals";
import { RotateIcon } from "./Icons";
import { RuntimeDock } from "./RuntimeDock";
import {
  AppShell,
  Avatar,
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
  demoCards as items,
  initialScenario,
  scenarioAgent,
  scenarioColumns,
  scenarioConversationThreads,
  scenarioInboxBadge,
  scenarioInboxItems,
  scenarioLinkedThread,
  scenarioReducer,
  steps,
  releaseVersion,
  type DemoInboxId,
  type DemoQuoteKey,
  type DemoSpeaker,
  type DemoView,
  type ScenarioAction,
} from "./workspace-demo";

const detailId = "demo-card-detail";
const viewTitleId = "demo-view-title";
const motionQuery = "(prefers-reduced-motion: reduce)";
const delay = [800, 2850, 2700, 3150];
const feedbackHandoffDelay = 700;
const flightId = "owl-card-flight";

export function InteractiveWorkspace({ demo }: { demo: SiteCopy["demo"] }) {
  const [state, dispatch] = useReducer(scenarioReducer, initialScenario);
  const {
    step,
    view,
    playing,
    selected,
    pressing,
    feedbackDone,
    polishAssigned,
  } = state;
  const [visible, setVisible] = useState(false);
  const [reduced, setReduced] = useState(false);
  const root = useRef<HTMLElement>(null);
  const board = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const viewHeading = useRef<HTMLHeadingElement>(null);
  const surfaceView = useRef<HTMLElement>(null);
  const cursor = useRef<HTMLSpanElement>(null);
  const cursorPoint = useRef<{ x: number; y: number } | null>(null);
  const pendingFocus = useRef(false);
  const pendingSurfaceFocus = useRef(false);
  const revealCard = useRef(false);
  const rects = useRef(new Map<string, DOMRect>());
  const [announcement, setAnnouncement] = useState("");
  const [approvedByVisitor, setApprovedByVisitor] = useState(false);
  const columns = scenarioColumns(state);
  const activeColumn = (Object.keys(columns) as DemoColumn[]).find((key) =>
    columns[key].includes(selected),
  )!;
  const item = items[selected];
  const copy = demo.preview;
  const feedbackView = view === "board" && selected === "feedback";
  const boardTitle = feedbackView ? demo.otherBoard : demo.board;
  const viewTitle = {
    board: boardTitle,
    inbox: demo.inbox,
    channel: "release",
    dm: "@Space",
  }[view];
  const caption =
    step === 3 && !feedbackDone
      ? copy.resumed
      : step
        ? copy.beats[step - 1]
        : copy.start;
  const hint = columns.blocked.includes("onboarding")
    ? copy.hint[2]
    : step === 0
      ? copy.hint[0]
      : copy.hint[1];
  const playingMotion = playing && !reduced;
  const cursorTarget =
    visible && playingMotion
      ? step === 0
        ? "pickup"
        : step === 2 && selected === "onboarding"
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
    return () => media.removeEventListener("change", update);
  }, []);

  useEffect(() => {
    const scroll = board.current;
    if (!scroll) {
      setVisible(false);
      return;
    }
    if (!("IntersectionObserver" in window)) {
      setVisible(true);
      return;
    }
    const observer = new IntersectionObserver(
      ([entry]) => {
        setVisible(Boolean(entry?.isIntersecting));
      },
      { threshold: 0.18 },
    );
    observer.observe(scroll);
    return () => observer.disconnect();
  }, [view]);

  useEffect(() => {
    if (!visible || !playingMotion || window.matchMedia(motionQuery).matches)
      return;
    const timer = window.setTimeout(
      () => apply({ type: "tick" }),
      pressing
        ? 320
        : step === 3 && !feedbackDone
          ? feedbackHandoffDelay
          : delay[step],
    );
    return () => window.clearTimeout(timer);
  }, [visible, playingMotion, pressing, step, feedbackDone]);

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
          { transform: `translate3d(${x}px, ${y}px, 0) scale(1)` },
          {
            transform: `translate3d(${x * 0.42}px, ${y * 0.42 - 6}px, 0) scale(1.018)`,
            offset: 0.42,
          },
          { transform: "translate3d(0, 0, 0) scale(1)" },
        ],
        {
          id: flightId,
          duration: 480,
          easing: "cubic-bezier(0.22, 1, 0.36, 1)",
        },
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
        ? '[data-demo-card="onboarding"] button'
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

  useLayoutEffect(() => {
    if (!pendingSurfaceFocus.current || view === "board") return;
    pendingSurfaceFocus.current = false;
    const title = viewHeading.current;
    const panel = surfaceView.current;
    (title ?? panel)?.focus({ preventScroll: true });
    const anchor = title ?? panel;
    if (!anchor || !panel) return;
    const header = document.querySelector<HTMLElement>(
      "[data-owl-site-header]",
    );
    const topInset = (header?.getBoundingClientRect().height ?? 62) + 12;
    const anchorRect = anchor.getBoundingClientRect();
    const panelRect = panel.getBoundingClientRect();
    if (anchorRect.top < topInset || panelRect.top > window.innerHeight - 120) {
      window.scrollTo({
        top: Math.max(0, window.scrollY + anchorRect.top - topInset),
        behavior: "instant",
      });
    }
  }, [view]);

  useEffect(() => {
    if (!reduced) return;
    for (const animation of root.current?.getAnimations({ subtree: true }) ??
      []) {
      if (animation.id === flightId) animation.cancel();
    }
  }, [reduced]);

  function focusDetail() {
    const target = heading.current;
    if (!target) return;
    target.focus({ preventScroll: true });
    const header = document.querySelector<HTMLElement>(
      "[data-owl-site-header]",
    );
    const topInset = (header?.getBoundingClientRect().height ?? 62) + 12;
    const rect = target.getBoundingClientRect();
    if (rect.top < topInset || rect.bottom > window.innerHeight) {
      target.scrollIntoView({ block: "nearest", behavior: "instant" });
    }
  }

  function selectCard(key: DemoCardKey) {
    if (view !== "board") pendingFocus.current = true;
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
        person={owner === "scout" || owner === "builder" ? "maya" : owner}
      />
    );
  }

  function act(type: "approve" | "finish" | "assign", message: string) {
    pendingFocus.current = true;
    setAnnouncement(message);
    if (type === "approve") setApprovedByVisitor(true);
    apply({ type });
  }

  function navigate(nextView: DemoView) {
    apply({ type: "navigate", view: nextView });
  }

  function openSurface(nextView: Exclude<DemoView, "board">) {
    pendingSurfaceFocus.current = true;
    navigate(nextView);
  }

  function inboxAction(id: DemoInboxId) {
    if (id === "channelMention") openSurface("channel");
    else if (id === "dmReply") openSurface("dm");
    else selectCard(id === "gate" ? "onboarding" : "release");
  }

  function quoteText(quote: DemoQuoteKey): string {
    switch (quote) {
      case "channelInviteProposal":
        return demo.channelView.messages[0];
      case "channelInviteLinked":
        return demo.channelView.messages[1];
      case "channelInviteApproved":
        return demo.gate.approved;
      case "channelFeedbackPinned":
        return inboxCopy.items.updateDone;
      case "channelReleaseWorking":
        return inboxCopy.items.updateWorking;
      case "channelReleaseReady":
        return demo.channelView.messages[2];
      case "dmOnboardingQueued":
        return copy.assigned;
      case "dmOnboardingWaiting":
        return demo.dmView.messages[0];
      case "dmOnboardingResumed":
        return copy.resumed;
      case "dmInviteReply":
        return demo.dmView.messages[1];
      case "dmPolishAssigned":
        return copy.polishAssigned;
    }
  }

  function renderSpeaker(speaker: DemoSpeaker) {
    if (speaker === "space")
      return <DemoAgent demo={demo} agent="space" state="ready" />;
    if (speaker === "you")
      return (
        <Avatar mark={demo.dmView.you.slice(0, 1)} name={demo.dmView.you} />
      );
    return <DemoPerson demo={demo} person={speaker} />;
  }

  const inboxBadge = scenarioInboxBadge(state);
  const inboxCopy = demo.inboxView;
  const linked = scenarioLinkedThread(state);
  const inboxItems = [
    {
      id: "gate",
      category: "action",
      icon: <StatusIcon kind="blocked" />,
      text: inboxCopy.items.actionReady,
      card: "onboarding",
    },
    {
      id: "channelMention",
      category: "mention",
      icon: <DemoIcon name="chat" />,
      text: inboxCopy.items.channelMention,
    },
    {
      id: "dmReply",
      category: "mention",
      icon: <DemoIcon name="chat" />,
      text: inboxCopy.items.dmReply,
    },
    {
      id: "update",
      category: "update",
      icon: <StatusIcon kind="done" />,
      text: feedbackDone
        ? inboxCopy.items.updateDone
        : inboxCopy.items.updateWorking,
      card: "release",
    },
  ] as const;
  const visibleInboxItems = scenarioInboxItems(state);
  const canRestore = visibleInboxItems.some((id) =>
    state.doneInbox.includes(id),
  );
  const conversation = view === "dm" ? demo.dmView : demo.channelView;
  const conversationThreads =
    view === "dm" || view === "channel"
      ? scenarioConversationThreads(state, view)
      : [];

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
            <nav className="workspace-nav" aria-label={demo.workspace}>
              <button
                type="button"
                className="sidebar-nav-button"
                aria-current={view === "inbox" ? "page" : undefined}
                onClick={() => navigate("inbox")}
              >
                <DemoIcon name="inbox" />
                <span>{demo.inbox}</span>
                {inboxBadge.count > 0 && (
                  <bdi
                    className="inbox-count"
                    data-gate={inboxBadge.hasGate || undefined}
                    dir="ltr"
                  >
                    {inboxBadge.count}
                  </bdi>
                )}
              </button>
            </nav>
            <p className="sidebar-label">{demo.boards}</p>
            <div className="workspace-nav">
              <button
                type="button"
                className="sidebar-nav-button"
                aria-current={
                  view === "board" && !feedbackView ? "page" : undefined
                }
                onClick={() => {
                  if (selected === "feedback")
                    apply({ type: "select", card: "onboarding" });
                  else navigate("board");
                }}
              >
                <DemoIcon name="board" />
                <span>{demo.board}</span>
              </button>
              <button
                type="button"
                className="sidebar-nav-button"
                aria-current={feedbackView ? "page" : undefined}
                onClick={() => {
                  apply({ type: "select", card: "feedback" });
                }}
              >
                <DemoIcon name="board" />
                <span>{demo.otherBoard}</span>
              </button>
            </div>
            <p className="sidebar-label">{demo.channels}</p>
            <div className="workspace-nav">
              <span className="sidebar-nav-row">
                <DemoIcon name="hash" />
                <span>general</span>
              </span>
              <button
                type="button"
                className="sidebar-nav-button"
                aria-current={view === "channel" ? "page" : undefined}
                onClick={() => navigate("channel")}
              >
                <DemoIcon name="hash" />
                <bdi dir="ltr">release</bdi>
                {!state.channelRead && (
                  <span className="nav-cue" aria-label="unread">
                    @
                  </span>
                )}
              </button>
            </div>
            <p className="sidebar-label">{demo.dms}</p>
            <div className="workspace-nav">
              <button
                type="button"
                className="sidebar-nav-button"
                aria-current={view === "dm" ? "page" : undefined}
                onClick={() => navigate("dm")}
              >
                <span
                  className="presence-dot presence-dot--online"
                  aria-hidden="true"
                />
                <bdi dir="ltr">@Space</bdi>
              </button>
              <span className="sidebar-nav-row">
                <span
                  className="presence-dot presence-dot--busy"
                  aria-hidden="true"
                />
                <bdi dir="ltr">@Builder</bdi>
              </span>
            </div>
            <div className="workspace-nav workspace-nav--resources">
              <span className="sidebar-nav-row">
                <DemoIcon name="files" />
                <span>{demo.files}</span>
              </span>
              <span className="sidebar-nav-row">
                <DemoIcon name="link" />
                <span>{demo.automation}</span>
              </span>
              <span className="sidebar-nav-row">
                <DemoIcon name="fleet" />
                <span>{demo.fleet}</span>
              </span>
            </div>
          </Sidebar>
        }
        topBar={
          <>
            <TopBar
              context={
                <>
                  {view === "dm" ? (
                    <span
                      className="presence-dot presence-dot--online"
                      aria-hidden="true"
                    />
                  ) : (
                    <DemoIcon
                      name={
                        view === "inbox"
                          ? "inbox"
                          : view === "channel"
                            ? "hash"
                            : "board"
                      }
                    />
                  )}
                  <h2 id={viewTitleId} ref={viewHeading} tabIndex={-1}>
                    {view === "dm" || view === "channel" ? (
                      <bdi dir="ltr">{viewTitle}</bdi>
                    ) : (
                      viewTitle
                    )}
                  </h2>
                  {view === "board" && (
                    <Pill>
                      <bdi dir="ltr">{releaseVersion}</bdi>
                    </Pill>
                  )}
                </>
              }
              actions={
                view === "inbox" && canRestore ? (
                  <Button
                    variant="quiet"
                    onClick={() => {
                      root.current
                        ?.querySelector<HTMLButtonElement>(".inbox-item-main")
                        ?.focus();
                      apply({ type: "restoreInbox" });
                    }}
                  >
                    {inboxCopy.restore}
                  </Button>
                ) : view === "board" && step === 2 ? (
                  <Button
                    className="demo-attention"
                    variant="quiet"
                    onClick={() => selectCard("onboarding")}
                  >
                    <StatusIcon kind="blocked" />
                    {demo.gate.cue}
                  </Button>
                ) : undefined
              }
            />
            <nav className="workspace-surface-tabs" aria-label={demo.workspace}>
              <button
                type="button"
                className="surface-tab"
                aria-current={view === "board" ? "page" : undefined}
                onClick={() => navigate("board")}
              >
                <DemoIcon name="board" />
                <span>{boardTitle}</span>
              </button>
              <button
                type="button"
                className="surface-tab"
                aria-current={view === "inbox" ? "page" : undefined}
                onClick={() => navigate("inbox")}
              >
                <DemoIcon name="inbox" />
                <span>{demo.inbox}</span>
                {inboxBadge.count > 0 && (
                  <bdi
                    className="inbox-count"
                    data-gate={inboxBadge.hasGate || undefined}
                    dir="ltr"
                  >
                    {inboxBadge.count}
                  </bdi>
                )}
              </button>
              <button
                type="button"
                className="surface-tab"
                aria-current={view === "channel" ? "page" : undefined}
                onClick={() => navigate("channel")}
              >
                <DemoIcon name="hash" />
                <bdi dir="ltr">release</bdi>
                {!state.channelRead && (
                  <span className="nav-cue" aria-label="unread">
                    @
                  </span>
                )}
              </button>
              <button
                type="button"
                className="surface-tab"
                aria-current={view === "dm" ? "page" : undefined}
                onClick={() => navigate("dm")}
              >
                <span
                  className="presence-dot presence-dot--online"
                  aria-hidden="true"
                />
                <bdi dir="ltr">@Space</bdi>
              </button>
            </nav>
            <div
              className="scenario-bar"
              data-beat={step}
              data-playing={visible && playingMotion}
            >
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
                    setApprovedByVisitor(false);
                    setAnnouncement(demo.resetMessage);
                  }}
                >
                  <RotateIcon className="ui-icon" />
                  {demo.reset}
                </Button>
              </div>
              <p className="scenario-guidance">
                {approvedByVisitor && !columns.blocked.includes("onboarding")
                  ? copy.actionChain
                  : hint}
              </p>
            </div>
          </>
        }
      >
        {view === "board" ? (
          <div className="workspace-content">
            <div
              className="workspace-scroll"
              role="region"
              aria-label={boardTitle}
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
                        data-unlocked={key === "release" && feedbackDone}
                        data-running-agent={
                          column === "active" &&
                          Boolean(scenarioAgent(state, key))
                        }
                      >
                        <Card
                          identifier={items[key].id}
                          title={demo.cards[key].title}
                          priority={<DemoPriority demo={demo} card={key} />}
                          metadata={<DemoCardMeta demo={demo} card={key} />}
                          selected={key === selected}
                          gated={column === "blocked"}
                          context={
                            column === "blocked" ? (
                              <>
                                <StatusIcon kind="blocked" />
                                {demo.gate.cue}
                              </>
                            ) : key === "release" ? (
                              feedbackDone ? (
                                <>
                                  <StatusIcon kind="ready" />
                                  {copy.unlocked}
                                </>
                              ) : (
                                <>
                                  <DemoIcon name="link" />
                                  {demo.dependency}{" "}
                                  <bdi className="ui-id" dir="ltr">
                                    {items.feedback.id}
                                  </bdi>
                                </>
                              )
                            ) : key === "feedback" && feedbackDone ? (
                              <>
                                <DemoIcon name="file" />
                                <bdi className="ui-id" dir="ltr">
                                  feedback-notes.md v2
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
                    {column === "blocked" && columns[column].length === 0 && (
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
                <Pill>
                  <bdi dir="ltr">{releaseVersion}</bdi>
                </Pill>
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
                  {feedbackDone && selected === "feedback"
                    ? copy.feedbackHandoff
                    : feedbackDone && selected === "release"
                      ? copy.releaseUnlocked
                      : selected === "onboarding" && step === 0
                        ? copy.start
                        : demo.cards[selected].text}
                </p>
              )}
              <dl className="detail-fields">
                <div>
                  <dt>{demo.owner}</dt>
                  <dd>{identity(selected, activeColumn)}</dd>
                </div>
                {selected === "release" && (
                  <div>
                    <dt>{feedbackDone ? copy.unlocked : demo.dependency}</dt>
                    <dd>
                      <Pill>
                        <bdi dir="ltr" className="ui-id">
                          {items.feedback.id}
                        </bdi>
                      </Pill>
                    </dd>
                  </div>
                )}
                {(("machine" in item &&
                  (selected !== "onboarding" || step > 0)) ||
                  (selected === "polish" && polishAssigned)) && (
                  <div>
                    <dt>{demo.machine}</dt>
                    <dd>
                      <bdi dir="ltr" className="ui-id">
                        {"machine" in item ? item.machine : "macbook-pro"}
                      </bdi>
                    </dd>
                  </div>
                )}
                {"file" in item &&
                  (selected !== "feedback" || feedbackDone) && (
                    <div>
                      <dt>
                        {selected === "feedback" ? copy.pinned : demo.file}
                      </dt>
                      <dd>
                        <bdi dir="ltr" className="ui-id">
                          {item.file}
                        </bdi>
                      </dd>
                    </div>
                  )}
              </dl>
              {selected === "feedback" && !feedbackDone && (
                <Button
                  className="detail-action"
                  onClick={() =>
                    act(
                      "finish",
                      `${demo.columns.done}. ${items.release.id}: ${copy.unlocked}`,
                    )
                  }
                >
                  {copy.finish}
                </Button>
              )}
              {selected === "polish" && !polishAssigned && (
                <Button
                  className="detail-action"
                  onClick={() => act("assign", copy.polishAssigned)}
                >
                  {copy.assign} <bdi dir="ltr">Builder</bdi>
                </Button>
              )}
              {linked && (
                <div className="detail-linked">
                  <button
                    type="button"
                    className="detail-thread-link"
                    data-linked-card={linked.card}
                    onClick={() => openSurface(linked.view)}
                  >
                    <span className="detail-thread-head">
                      {linked.view === "dm" ? (
                        <>
                          <span
                            className="presence-dot presence-dot--online"
                            aria-hidden="true"
                          />
                          <bdi dir="ltr">@Space</bdi>
                        </>
                      ) : (
                        <>
                          <DemoIcon name="hash" />
                          <bdi dir="ltr">release</bdi>
                          <span aria-hidden="true">·</span>
                          {linked.speaker === "space" ? (
                            <bdi dir="ltr">@Space</bdi>
                          ) : (
                            <span>{demo.people[linked.speaker]}</span>
                          )}
                        </>
                      )}
                      <DemoIcon name="arrow" />
                    </span>
                    <p className="detail-thread-quote">
                      {quoteText(linked.quote)}
                    </p>
                  </button>
                </div>
              )}
            </aside>
          </div>
        ) : view === "inbox" ? (
          <section
            className="workspace-view"
            aria-labelledby={viewTitleId}
            ref={surfaceView}
          >
            <div className="inbox-list">
              {inboxItems.map((entry) => {
                if (!visibleInboxItems.includes(entry.id)) return null;
                const done = state.doneInbox.includes(entry.id);
                return (
                  <article
                    className={`inbox-item${done ? " is-done" : ""}`}
                    key={entry.id}
                  >
                    <button
                      type="button"
                      className="inbox-item-main"
                      onClick={() => inboxAction(entry.id)}
                    >
                      <span className="inbox-item-icon">{entry.icon}</span>
                      <span className="inbox-item-copy">
                        <strong>{inboxCopy.categories[entry.category]}</strong>
                        <span>{entry.text}</span>
                      </span>
                      {"card" in entry && (
                        <bdi className="ui-id" dir="ltr">
                          {items[entry.card].id}
                        </bdi>
                      )}
                    </button>
                    <Button
                      variant="quiet"
                      className="inbox-done"
                      onClick={() =>
                        apply({ type: "toggleInbox", id: entry.id })
                      }
                    >
                      {done ? inboxCopy.restore : inboxCopy.markDone}
                    </Button>
                  </article>
                );
              })}
              {inboxBadge.count === 0 && (
                <p className="inbox-empty">{inboxCopy.empty}</p>
              )}
            </div>
          </section>
        ) : (
          <section
            className="workspace-view conversation-view"
            aria-labelledby={viewTitleId}
            ref={surfaceView}
          >
            <p className="conversation-context">
              {view === "dm" ? demo.dmView.newContext : demo.channelView.topic}
            </p>
            <div className="conversation-messages">
              {conversationThreads.map((thread) => (
                <div
                  className="conversation-thread"
                  key={thread.card}
                  data-thread-card={thread.card}
                  data-active={thread.card === selected || undefined}
                >
                  {thread.messages.map((entry) => (
                    <div className="conversation-message" key={entry.quote}>
                      {renderSpeaker(entry.speaker)}
                      <p>{quoteText(entry.quote)}</p>
                    </div>
                  ))}
                  <button
                    type="button"
                    className="conversation-card-link"
                    data-card-link={thread.card}
                    onClick={() => selectCard(thread.card)}
                  >
                    <DemoIcon name="link" />
                    <bdi className="ui-id" dir="ltr">
                      {items[thread.card].id}
                    </bdi>
                    <span aria-hidden="true">·</span>
                    <span>{demo.cards[thread.card].title}</span>
                  </button>
                </div>
              ))}
            </div>
            <p className="conversation-composer">
              <DemoIcon name="chat" />
              {conversation.composerHint}
            </p>
          </section>
        )}
        <p className="sr-only" role="status">
          {announcement}
        </p>
      </AppShell>
      {view === "board" && (
        <RuntimeDock
          demo={demo}
          state={state}
          onSelect={selectCard}
          detailId={detailId}
        />
      )}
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
