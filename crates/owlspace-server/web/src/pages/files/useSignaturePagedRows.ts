import { useCallback, useLayoutEffect, useRef, useState } from "react";

type Page<Row> = { rows: Row[]; nextAfter: string | null };

export function useSignaturePagedRows<Row>({
  scope,
  first,
  rowId,
  version,
  loadPage,
}: {
  scope: string;
  first: Page<Row> | undefined;
  rowId: (_row: Row) => string;
  version?: number | null | undefined;
  loadPage: (_cursor: string) => Promise<Page<Row>>;
}) {
  const signature = JSON.stringify([
    scope,
    version,
    first?.nextAfter,
    first?.rows.map(rowId),
  ]);
  const currentSignature = useRef(signature);
  const epoch = useRef(0);
  const loading = useRef(false);
  const [tail, setTail] = useState<Page<Row> & { signature: string }>();
  const [request, setRequest] = useState<{ pending: boolean; error: unknown }>({
    pending: false,
    error: null,
  });
  const reset = useCallback(() => {
    epoch.current++;
    loading.current = false;
    setTail(undefined);
    setRequest({ pending: false, error: null });
  }, []);
  useLayoutEffect(() => {
    if (currentSignature.current === signature) return;
    currentSignature.current = signature;
    reset();
  }, [reset, signature]);
  const active = tail?.signature === signature ? tail : undefined;
  const nextAfter = active ? active.nextAfter : (first?.nextAfter ?? null);
  const rows = first
    ? [
        ...first.rows,
        ...(active?.rows ?? []).filter(
          (row) => !first.rows.some((head) => rowId(head) === rowId(row)),
        ),
      ]
    : [];

  async function loadMore() {
    if (!nextAfter || loading.current || currentSignature.current !== signature)
      return;
    const startEpoch = epoch.current;
    loading.current = true;
    setRequest({ pending: true, error: null });
    let error: unknown = null;
    try {
      const next = await loadPage(nextAfter);
      if (epoch.current === startEpoch)
        setTail({
          signature,
          rows: [...(active?.rows ?? []), ...next.rows],
          nextAfter: next.nextAfter,
        });
    } catch (failure) {
      error = failure;
    } finally {
      if (epoch.current === startEpoch) {
        loading.current = false;
        setRequest({ pending: false, error });
      }
    }
  }

  return {
    rows,
    nextAfter,
    loadMore,
    reset,
    ...request,
    clearError: () => {
      if (!loading.current) setRequest({ pending: false, error: null });
    },
  };
}
