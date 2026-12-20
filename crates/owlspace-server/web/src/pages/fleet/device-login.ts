import type { Schema } from "../../api/session";

type Login = Schema<"RuntimeLogin">;
export type LoginProvider = Schema<"RuntimeLoginProvider">;
type Action = "start" | "check" | "cancel";

export type DeviceLoginState = {
  operation?: string;
  record?: Login;
  error?: unknown;
  action?: "start" | "cancel";
  verifying?: boolean;
};

export function loginActive({ operation, record }: DeviceLoginState) {
  return (
    !!operation &&
    (!record ||
      record.status === "pending" ||
      record.status === "running" ||
      record.status === "publishing")
  );
}

type Transport = (
  _action: Action,
  _operation: string,
  _signal: AbortSignal,
  _provider?: LoginProvider,
) => Promise<Login>;

type Visibility = Pick<
  Document,
  "hidden" | "addEventListener" | "removeEventListener"
>;
type Connectivity = Pick<Window, "addEventListener" | "removeEventListener">;

// One controller per Browser identity, Workspace and Machine. Core owns
// terminal outcomes; this controller never expires or succeeds an operation.
export class DeviceLoginSession {
  #state: DeviceLoginState = {};
  #pending: AbortController | undefined;
  #timer?: ReturnType<typeof setTimeout>;
  #disposed = false;
  readonly #request: Transport;
  readonly #knownRejection: (_error: unknown) => boolean;
  readonly #changed: (_state: DeviceLoginState) => void;
  readonly #published: () => void;
  readonly #page: Visibility;
  readonly #host: Connectivity;

  constructor(
    request: Transport,
    knownRejection: (_error: unknown) => boolean,
    changed: (_state: DeviceLoginState) => void,
    published: () => void,
    page: Visibility = document,
    host: Connectivity = window,
  ) {
    this.#request = request;
    this.#knownRejection = knownRejection;
    this.#changed = changed;
    this.#published = published;
    this.#page = page;
    this.#host = host;
    page.addEventListener("visibilitychange", this.#visibility);
    host.addEventListener("online", this.#visibility);
  }

  async start(operation: string, provider: LoginProvider) {
    if (this.#disposed || loginActive(this.#state)) return;
    this.#update({ operation, action: "start" });
    await this.#run("start", operation, provider);
  }

  async cancel() {
    const { operation, action } = this.#state;
    if (!operation || action || !loginActive(this.#state)) return;
    this.#stopCheck();
    this.#update({ ...this.#withoutChallenge(), action: "cancel" });
    await this.#run("cancel", operation);
  }

  dispose() {
    this.#disposed = true;
    this.#stopCheck();
    this.#page.removeEventListener("visibilitychange", this.#visibility);
    this.#host.removeEventListener("online", this.#visibility);
  }

  #update(next: DeviceLoginState) {
    this.#state = next;
    this.#changed(next);
  }

  #withoutChallenge() {
    const { record } = this.#state;
    return record
      ? { ...this.#state, record: { ...record, challenge: null } }
      : this.#state;
  }

  #stopCheck() {
    clearTimeout(this.#timer);
    this.#pending?.abort();
    this.#pending = undefined;
  }

  #visibility = () => {
    if (this.#disposed || !loginActive(this.#state)) return;
    if (this.#page.hidden) {
      if (!this.#state.action) this.#stopCheck();
      this.#update(this.#withoutChallenge());
    } else {
      this.#check();
    }
  };

  #check() {
    const { operation, action } = this.#state;
    if (
      this.#disposed ||
      this.#page.hidden ||
      this.#pending ||
      action ||
      !operation ||
      !loginActive(this.#state)
    )
      return;
    clearTimeout(this.#timer);
    void this.#run("check", operation);
  }

  async #run(action: Action, operation: string, provider?: LoginProvider) {
    const controller = new AbortController();
    this.#pending = controller;
    try {
      let record = await this.#request(
        action,
        operation,
        controller.signal,
        provider,
      );
      if (controller.signal.aborted || this.#disposed) return;
      if (this.#page.hidden) record = { ...record, challenge: null };
      this.#update({ operation, record });
      if (record.status === "succeeded") this.#published();
    } catch (error) {
      if (controller.signal.aborted || this.#disposed) return;
      if (this.#knownRejection(error)) {
        // Keep a real create error instead of replacing it with a check for an
        // operation Core rejected. On later checks, retain only Core's outcome.
        this.#update({ error: this.#state.error ?? error });
      } else {
        const { record } = this.#withoutChallenge();
        this.#update({
          operation,
          ...(record && { record }),
          verifying: true,
          error,
        });
      }
    } finally {
      if (this.#pending === controller) this.#pending = undefined;
      if (
        !controller.signal.aborted &&
        !this.#page.hidden &&
        loginActive(this.#state)
      ) {
        this.#timer = setTimeout(() => this.#check(), 4_000);
      }
    }
  }
}
