import {
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { historyBlock } from "../../api/channel-history";
import { isMessageEndVisible } from "./useReadCursor";
import type { VisibleMessages } from "./useChannelHistory";

const overscan = 200;
type Mode = "followLatest" | "readingHistory" | "seeking";
type Anchor = { id: string; offset: number };

function showLatest(scroller: HTMLElement, id: string) {
  scroller.scrollTop = scroller.scrollHeight;
  const message = document.getElementById(id);
  if (message && !isMessageEndVisible(scroller, message))
    message.scrollIntoView({ block: "end" });
}

export function useTimelineViewport() {
  const viewport = useRef<HTMLDivElement>(null);
  const inner = useRef<HTMLDivElement>(null);
  const sentinel = useRef<HTMLDivElement>(null);
  const [mode, setMode] = useState<Mode>("seeking");
  const [visible, setVisible] = useState<VisibleMessages>();
  const anchor = useRef<Anchor | undefined>(undefined);
  const lastTop = useRef(0);
  const lastPosition = useRef<string | undefined>(undefined);
  const latestSeen = useRef<number | undefined>(undefined);
  const [newMessages, setNewMessages] = useState(false);
  return {
    viewport,
    inner,
    sentinel,
    mode,
    setMode,
    visible,
    anchor,
    lastTop,
    lastPosition,
    latestSeen,
    newMessages,
    setNewMessages,
    setVisible,
  };
}

export function useTimelinePosition(
  view: ReturnType<typeof useTimelineViewport>,
  {
    position,
    ready,
    lastId,
    lastReadableId,
    serverTailSeq,
    hasEarlier,
    firstSeq,
    autoEarlier,
    onEarlier,
  }: {
    position: string | undefined;
    ready: boolean;
    lastId: string;
    lastReadableId: string | undefined;
    serverTailSeq: number | undefined;
    hasEarlier: boolean;
    firstSeq: number | undefined;
    autoEarlier: boolean;
    onEarlier: () => void;
  },
) {
  const {
    viewport,
    inner,
    sentinel,
    anchor,
    lastTop,
    lastPosition,
    mode,
    setMode,
    latestSeen,
    setNewMessages,
    setVisible,
  } = view;
  function measure() {
    const scroller = viewport.current;
    if (!scroller) return;
    const port = scroller.getBoundingClientRect();
    let first: number | undefined;
    let last: number | undefined;
    anchor.current = undefined;
    for (const row of scroller.querySelectorAll<HTMLElement>(
      "[data-message-seq]",
    )) {
      const bounds = row.getBoundingClientRect();
      if (bounds.bottom <= port.top - overscan) continue;
      if (bounds.top >= port.bottom + overscan) break;
      const seq = Number(row.dataset.messageSeq);
      first ??= seq;
      last = seq;
      if (bounds.bottom > port.top && !anchor.current)
        anchor.current = { id: row.id, offset: bounds.top - port.top };
    }
    setVisible((previous) => {
      if (first === undefined || last === undefined) return undefined;
      return previous &&
        historyBlock(previous.first) === historyBlock(first) &&
        historyBlock(previous.last) === historyBlock(last)
        ? previous
        : { first, last };
    });
  }
  function stabilize() {
    const scroller = viewport.current;
    if (!scroller || !ready) return;
    const target = position ? document.getElementById(position) : undefined;
    if (lastPosition.current !== position || mode === "seeking") {
      if (position && !target) return;
      if (target) target.scrollIntoView({ block: "center" });
      else showLatest(scroller, lastId);
      lastPosition.current = position;
      setMode(
        target && target.id !== lastReadableId
          ? "readingHistory"
          : "followLatest",
      );
      latestSeen.current = serverTailSeq;
      setNewMessages(false);
    } else if (mode === "followLatest") {
      showLatest(scroller, lastId);
      latestSeen.current = serverTailSeq;
      setNewMessages(false);
    } else {
      const saved = anchor.current;
      const node = saved && document.getElementById(saved.id);
      if (node)
        scroller.scrollTop +=
          node.getBoundingClientRect().top -
          scroller.getBoundingClientRect().top -
          saved.offset;
      if (latestSeen.current === undefined) latestSeen.current = serverTailSeq;
      else if (
        serverTailSeq !== undefined &&
        serverTailSeq > latestSeen.current
      )
        setNewMessages(true);
    }
    lastTop.current = scroller.scrollTop;
    measure();
  }
  useLayoutEffect(stabilize);
  const resized = useEffectEvent(stabilize);
  useEffect(() => {
    const observer = new window.ResizeObserver(() => resized());
    if (inner.current) observer.observe(inner.current);
    if (viewport.current) observer.observe(viewport.current);
    return () => observer.disconnect();
  }, [inner, viewport]);
  const load = useEffectEvent(onEarlier);
  useEffect(() => {
    if (
      !hasEarlier ||
      !autoEarlier ||
      mode === "seeking" ||
      !ready ||
      !sentinel.current
    )
      return;
    const observer = new window.IntersectionObserver(
      (entries) => {
        if (entries.some(({ isIntersecting }) => isIntersecting)) load();
      },
      { root: viewport.current, rootMargin: `${overscan}px 0px 0px` },
    );
    observer.observe(sentinel.current);
    return () => observer.disconnect();
  }, [autoEarlier, firstSeq, hasEarlier, mode, ready, sentinel, viewport]);
  return (scroller: HTMLElement, anchored: boolean) => {
    const top = scroller.scrollTop;
    if (top === lastTop.current) return;
    const end = scroller.scrollHeight - scroller.clientHeight;
    if (mode !== "seeking") {
      if (!anchored && top > lastTop.current && end - top <= 36)
        setMode("followLatest");
      else if (top < lastTop.current && end - top > 36)
        setMode("readingHistory");
    }
    lastTop.current = top;
    measure();
  };
}
