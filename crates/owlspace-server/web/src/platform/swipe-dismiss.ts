// CSS owns vertical scrolling and pinch zoom. Only a committed horizontal
// drag captures a pointer and suppresses the corresponding click.
export function bindSwipeDismiss(dialog: HTMLDialogElement, close: () => void) {
  const host = dialog.ownerDocument.defaultView!;
  const reduced = host.matchMedia("(prefers-reduced-motion: reduce)");
  const duration = 160;
  let gesture:
    | {
        id: number;
        x: number;
        y: number;
        sign: number;
        width: number;
        progress: number;
        lastTime: number;
        velocity: number;
        dragging: boolean;
      }
    | undefined;
  let exiting = false;
  let timer: number | undefined;
  let suppressUntil = 0;

  function clearMotion() {
    host.clearTimeout(timer);
    dialog.style.removeProperty("transition");
    dialog.style.removeProperty("translate");
  }
  function settle() {
    if (exiting) {
      exiting = false;
      close();
    }
    clearMotion();
  }
  function animate(x: number, dismiss: boolean) {
    exiting = dismiss;
    if (reduced.matches) {
      settle();
      return;
    }
    dialog.style.transition = `translate ${duration}ms cubic-bezier(.2,0,0,1)`;
    dialog.style.translate = `${x}px 0`;
    timer = host.setTimeout(settle, 180);
  }
  function release() {
    const previous = gesture;
    gesture = undefined;
    if (previous && dialog.hasPointerCapture(previous.id))
      dialog.releasePointerCapture(previous.id);
    return previous;
  }
  function cancel() {
    if (release()?.dragging) {
      suppressUntil = host.performance.now() + 350;
      animate(0, false);
    }
  }
  function pointerDown(event: PointerEvent) {
    if (event.pointerType !== "touch") return;
    if (!event.isPrimary) {
      cancel();
      return;
    }
    if (
      exiting ||
      !(event.target instanceof Element) ||
      !dialog.contains(event.target)
    )
      return;
    if (
      event.target.closest(
        "input, select, textarea, [contenteditable], video, audio, iframe",
      )
    )
      return;
    for (
      let element: Element | null = event.target;
      element && element !== dialog;
      element = element.parentElement
    ) {
      if (
        element.scrollWidth > element.clientWidth + 1 &&
        /^(auto|scroll)$/.test(host.getComputedStyle(element).overflowX)
      )
        return;
    }
    clearMotion();
    const width = dialog.getBoundingClientRect().width;
    if (!width) return;
    gesture = {
      id: event.pointerId,
      x: event.clientX,
      y: event.clientY,
      sign: host.getComputedStyle(dialog).direction === "rtl" ? 1 : -1,
      width,
      progress: 0,
      lastTime: event.timeStamp,
      velocity: 0,
      dragging: false,
    };
  }
  function pointerMove(event: PointerEvent) {
    if (!gesture || event.pointerId !== gesture.id) return;
    const delta = (event.clientX - gesture.x) * gesture.sign;
    const vertical = Math.abs(event.clientY - gesture.y);
    if (!gesture.dragging) {
      if ((vertical > 10 && vertical >= Math.abs(delta)) || delta < -10) {
        release();
        return;
      }
      if (delta <= 10 || delta <= vertical) return;
      gesture.dragging = true;
      dialog.setPointerCapture(event.pointerId);
    }
    const progress = Math.min(gesture.width, Math.max(0, delta));
    if (event.timeStamp > gesture.lastTime)
      gesture.velocity =
        (progress - gesture.progress) / (event.timeStamp - gesture.lastTime);
    gesture.lastTime = event.timeStamp;
    gesture.progress = progress;
    dialog.style.translate = `${gesture.sign * progress}px 0`;
  }
  function pointerUp(event: PointerEvent) {
    if (!gesture || event.pointerId !== gesture.id) return;
    const completed = release()!;
    if (!completed.dragging) return;
    suppressUntil = host.performance.now() + 350;
    const { progress, width, velocity, lastTime, sign } = completed;
    const dismiss =
      progress > width / 3 ||
      (progress > 32 && velocity > 0.5 && event.timeStamp - lastTime < 80);
    animate(dismiss ? sign * width : 0, dismiss);
  }
  function pointerCancel(event: PointerEvent) {
    if (event.pointerId === gesture?.id) cancel();
  }
  function lostPointerCapture(event: PointerEvent) {
    if (event.target === dialog && event.pointerId === gesture?.id) cancel();
  }
  function click(event: MouseEvent) {
    if (event.detail === 0 || host.performance.now() >= suppressUntil) return;
    if ("pointerType" in event && event.pointerType !== "touch") return;
    suppressUntil = 0;
    event.preventDefault();
    event.stopImmediatePropagation();
  }
  function transition(event: TransitionEvent) {
    if (event.target === dialog && event.propertyName === "translate") settle();
  }
  host.addEventListener("pointerdown", pointerDown, true);
  host.addEventListener("pointermove", pointerMove);
  host.addEventListener("pointerup", pointerUp);
  host.addEventListener("pointercancel", pointerCancel);
  dialog.addEventListener("lostpointercapture", lostPointerCapture);
  dialog.addEventListener("click", click, true);
  dialog.addEventListener("transitionend", transition);
  dialog.addEventListener("transitioncancel", transition);
  return () => {
    host.removeEventListener("pointerdown", pointerDown, true);
    host.removeEventListener("pointermove", pointerMove);
    host.removeEventListener("pointerup", pointerUp);
    host.removeEventListener("pointercancel", pointerCancel);
    dialog.removeEventListener("lostpointercapture", lostPointerCapture);
    dialog.removeEventListener("click", click, true);
    dialog.removeEventListener("transitionend", transition);
    dialog.removeEventListener("transitioncancel", transition);
    release();
    clearMotion();
  };
}
