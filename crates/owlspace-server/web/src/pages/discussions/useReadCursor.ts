import { useEffect, useEffectEvent, useRef, type RefObject } from "react";
import { useAction } from "../../components/ui/action";
import {
  advanceChannelReadCursor,
  type DiscussionPath,
} from "../../api/discussions";

export function isMessageEndVisible(
  scroller: HTMLElement,
  message: HTMLElement,
) {
  const content = message.getBoundingClientRect();
  const scrollport = scroller.getBoundingClientRect();
  // The end of the real message must be visible, including for a long message
  // taller than the viewport. Being close enough to auto-scroll isn't proof.
  return (
    content.bottom > scrollport.top && content.bottom <= scrollport.bottom + 1
  );
}

export function useReadCursor({
  path,
  account,
  viewport,
  candidate,
  followLatest,
  refreshTime,
  requestedAt,
  interruptedAt,
  refreshTail,
  onError,
}: {
  path: DiscussionPath;
  account: string;
  viewport: RefObject<HTMLDivElement | null>;
  candidate: { id: string; seq: number } | undefined;
  followLatest: boolean;
  refreshTime: number;
  requestedAt: number;
  interruptedAt: number;
  refreshTail: (_options: { cancelRefetch: boolean }) => Promise<{
    data: { requestedAt: number } | undefined;
    error: unknown;
  }>;
  onError: (_error: unknown) => void;
}) {
  const confirmed = useRef(0);
  const readAfter = useRef(0);
  const refreshOnResume = useEffectEvent(refreshTail);
  useEffect(() => {
    let pending = false;
    let disposed = false;
    const requireFreshTail = (event: Event) => {
      if (
        event.type === "pageshow" &&
        !(event as PageTransitionEvent).persisted
      )
        return;
      readAfter.current = performance.now();
      if (
        pending ||
        !navigator.onLine ||
        document.visibilityState !== "visible" ||
        !document.hasFocus()
      )
        return;
      pending = true;
      // The workspace’s full sync is throttled; the active discussion tail is not.
      void Promise.resolve()
        .then(async () => {
          while (!disposed) {
            const cutoff = readAfter.current;
            const result = await refreshOnResume({ cancelRefetch: false });
            if (
              result.error ||
              !result.data ||
              result.data.requestedAt >= Math.max(cutoff, readAfter.current)
            )
              break;
          }
        })
        .finally(() => {
          pending = false;
        });
    };
    const docEvents = ["visibilitychange", "freeze", "resume"];
    const windowEvents = ["focus", "online", "pageshow"];
    for (const type of docEvents)
      document.addEventListener(type, requireFreshTail);
    for (const type of windowEvents)
      window.addEventListener(type, requireFreshTail);
    return () => {
      disposed = true;
      for (const type of docEvents)
        document.removeEventListener(type, requireFreshTail);
      for (const type of windowEvents)
        window.removeEventListener(type, requireFreshTail);
    };
  }, []);
  const attempted = useRef<{ seq: number; refreshTime: number } | null>(null);
  const action = useAction();
  const seq = candidate?.seq;
  const id = candidate?.id;
  function markRead() {
    if (!seq || seq <= confirmed.current) return;
    void action.run(async () => {
      attempted.current = { seq, refreshTime };
      try {
        const position = await advanceChannelReadCursor(path, account, seq);
        confirmed.current = Math.max(confirmed.current, position);
      } catch (error) {
        onError(error);
        throw error;
      }
    });
  }
  const observeVisibleTail = useEffectEvent(
    (scroller: HTMLElement, last: HTMLElement) => {
      if (
        !followLatest ||
        last.id !== `message-${id}` ||
        last.dataset.messageBodyComplete !== "true" ||
        requestedAt < Math.max(readAfter.current, interruptedAt) ||
        !navigator.onLine ||
        document.visibilityState !== "visible" ||
        !document.hasFocus() ||
        document.querySelector("dialog[open]") ||
        (attempted.current?.seq === seq &&
          attempted.current?.refreshTime === refreshTime)
      )
        return;
      if (isMessageEndVisible(scroller, last)) markRead();
    },
  );
  useEffect(() => {
    const scroller = viewport.current;
    const last = id && document.getElementById(`message-${id}`);
    if (
      !followLatest ||
      action.pending ||
      !scroller ||
      !last ||
      !scroller.contains(last)
    )
      return;
    let frame = 0;
    const check = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => observeVisibleTail(scroller, last));
    };
    const resize = new ResizeObserver(check);
    resize.observe(scroller);
    resize.observe(last);
    const body = new MutationObserver(check);
    body.observe(last, { attributeFilter: ["data-message-body-complete"] });
    scroller.addEventListener("scroll", check, { passive: true });
    document.addEventListener("focusin", check);
    check();
    return () => {
      cancelAnimationFrame(frame);
      resize.disconnect();
      body.disconnect();
      scroller.removeEventListener("scroll", check);
      document.removeEventListener("focusin", check);
    };
  }, [
    action.pending,
    followLatest,
    id,
    interruptedAt,
    refreshTime,
    requestedAt,
    viewport,
  ]);
  return { ...action, markRead };
}
