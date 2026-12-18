import { isStandalone, subscribeStandalone } from "../platform/platform.ts";

export type PagePhase = "active" | "grace" | "quiesced";
const graceMs = 15_000;

// A Workspace socket owns one subscription. Grace keeps an existing carrier;
// only an active page may open a new one.
export class PageLifecycle {
  #phase: PagePhase = "quiesced";
  #hiddenAt: number | undefined;
  #timer: number | undefined;
  #frozen = false;
  #pageHidden = false;
  #offline: boolean;
  #unsubscribeStandalone: () => void;
  #change: (_phase: PagePhase, _resumed: boolean) => void;
  #host: Window;
  #now: () => number;

  constructor(
    change: (_phase: PagePhase, _resumed: boolean) => void,
    host = window,
    now = Date.now,
  ) {
    this.#change = change;
    this.#host = host;
    this.#now = now;
    this.#offline = !host.navigator.onLine;
    const doc = host.document;
    if (!this.#offline && doc.visibilityState === "visible")
      this.#phase = "active";
    doc.addEventListener("visibilitychange", this.#event);
    doc.addEventListener("freeze", this.#event);
    doc.addEventListener("resume", this.#event);
    host.addEventListener("pagehide", this.#event);
    host.addEventListener("pageshow", this.#event);
    host.addEventListener("online", this.#event);
    host.addEventListener("offline", this.#event);
    this.#unsubscribeStandalone = subscribeStandalone(this.#update, host);
  }

  get phase() {
    return this.#phase;
  }

  #set(phase: PagePhase) {
    if (phase === this.#phase) return;
    const resumed = this.#phase === "quiesced" && phase === "active";
    this.#phase = phase;
    this.#change(phase, resumed);
  }

  #clearTimer() {
    this.#host.clearTimeout(this.#timer);
    this.#timer = undefined;
  }

  #update = () => {
    this.#clearTimer();
    const hidden = this.#host.document.visibilityState !== "visible";
    if (hidden) this.#hiddenAt ??= this.#now();
    const elapsed =
      this.#hiddenAt === undefined ? 0 : this.#now() - this.#hiddenAt;
    if (!hidden) this.#hiddenAt = undefined;
    if (
      this.#offline ||
      this.#frozen ||
      this.#pageHidden ||
      (hidden && isStandalone(this.#host)) ||
      elapsed >= graceMs
    )
      this.#set("quiesced");
    if (this.#offline || this.#frozen || this.#pageHidden) return;
    if (!hidden) this.#set("active");
    else if (this.#phase !== "quiesced") {
      this.#set("grace");
      this.#timer = this.#host.setTimeout(this.#update, graceMs - elapsed);
    }
  };

  #event = (event: Event) => {
    switch (event.type) {
      case "freeze":
        this.#frozen = true;
        break;
      case "resume":
        this.#frozen = false;
        break;
      case "pagehide":
        this.#pageHidden = true;
        break;
      case "pageshow":
        this.#pageHidden = false;
        break;
      case "offline":
        this.#offline = true;
        break;
      case "online":
        this.#offline = false;
        break;
    }
    this.#update();
  };

  dispose() {
    this.#clearTimer();
    const doc = this.#host.document;
    doc.removeEventListener("visibilitychange", this.#event);
    doc.removeEventListener("freeze", this.#event);
    doc.removeEventListener("resume", this.#event);
    this.#host.removeEventListener("pagehide", this.#event);
    this.#host.removeEventListener("pageshow", this.#event);
    this.#host.removeEventListener("online", this.#event);
    this.#host.removeEventListener("offline", this.#event);
    this.#unsubscribeStandalone();
  }
}
