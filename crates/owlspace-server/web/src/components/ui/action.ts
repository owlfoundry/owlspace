import { reviewedRevision } from "../../api/revision-draft";
import { useRef, useState } from "react";
import { ApiError, QuotaError } from "../../api/session";

export function useAction() {
  const lock = useRef(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<unknown>(null);
  async function run(action: () => Promise<void>) {
    if (lock.current) return;
    lock.current = true;
    setPending(true);
    setError(null);
    try {
      await action();
    } catch (error) {
      setError(error);
    } finally {
      lock.current = false;
      setPending(false);
    }
  }
  const clear = () => {
    if (!lock.current) setError(null);
  };
  return { run, clear, pending, error };
}

export const isRevisionConflict = (error: unknown) =>
  error instanceof ApiError &&
  error.status === 409 &&
  !(error instanceof QuotaError);

export function useRevisionDraft<T extends { revision: number }>(latest?: T) {
  const [initial] = useState(latest);
  const [revision, setRevision] = useState(initial?.revision);
  const [rejected, setRejected] = useState<number>();
  return {
    initial,
    ...reviewedRevision(revision, rejected, latest?.revision),
    acceptLatest: () =>
      setRevision(
        reviewedRevision(revision, rejected, latest?.revision, true).revision,
      ),
    reject: () => setRejected(revision),
  };
}

export function field(form: FormData, name: string) {
  return String(form.get(name) ?? "");
}
