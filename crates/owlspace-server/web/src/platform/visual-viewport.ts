import { desktopQuery, isAppleMobile } from "./platform.ts";

const editable =
  'textarea:not([readonly], [disabled]), input:not([readonly], [disabled], [type="button"], [type="checkbox"], [type="file"], [type="hidden"], [type="radio"], [type="range"], [type="reset"], [type="submit"]), [contenteditable]:not([contenteditable="false"])';

export function fitVisualViewport(root: HTMLElement, host = window) {
  const viewport = host.visualViewport;
  if (!viewport) return () => {};
  const desktop = host.matchMedia(desktopQuery);
  const coarse = host.matchMedia("(pointer: coarse)");
  const mobile =
    isAppleMobile(host.navigator) ||
    /Mobi|Android/i.test(host.navigator.userAgent);
  const doc = root.ownerDocument;
  let frame: number | undefined;
  let width = 0;
  let height = 0;
  const release = () => {
    root.style.removeProperty("--visible-height");
    root.style.removeProperty("--visible-top");
    root.removeAttribute("data-keyboard-open");
  };
  const update = () => {
    frame = undefined;
    if (
      host.innerWidth >= 960 ||
      !(coarse.matches || mobile) ||
      Math.abs(viewport.scale - 1) >= 0.01
    ) {
      height = 0;
      release();
      return;
    }
    if (width !== host.innerWidth) {
      width = host.innerWidth;
      height = 0;
    }
    height = Math.max(height, host.innerHeight, viewport.height);
    root.style.setProperty("--visible-height", `${viewport.height}px`);
    root.style.setProperty(
      "--visible-top",
      `${Math.max(0, viewport.offsetTop)}px`,
    );
    root.toggleAttribute(
      "data-keyboard-open",
      !!doc.activeElement?.closest(editable) && height - viewport.height > 100,
    );
  };
  const schedule = () => {
    frame ??= host.requestAnimationFrame(update);
  };
  viewport.addEventListener("resize", schedule);
  viewport.addEventListener("scroll", schedule);
  host.addEventListener("resize", schedule);
  desktop.addEventListener("change", schedule);
  coarse.addEventListener("change", schedule);
  doc.addEventListener("focusin", schedule);
  doc.addEventListener("focusout", schedule);
  update();
  return () => {
    viewport.removeEventListener("resize", schedule);
    viewport.removeEventListener("scroll", schedule);
    host.removeEventListener("resize", schedule);
    desktop.removeEventListener("change", schedule);
    coarse.removeEventListener("change", schedule);
    doc.removeEventListener("focusin", schedule);
    doc.removeEventListener("focusout", schedule);
    if (frame !== undefined) host.cancelAnimationFrame(frame);
    release();
  };
}
