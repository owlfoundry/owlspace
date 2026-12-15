import { useState, type ReactNode } from "react";
import { Button, ErrorState } from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";

type Versioned = { configuration_revision?: number | null };

type Draft<T> = { base: T; review?: { latest?: NonNullable<T> } };
type ReviewEvent<T> =
  { kind: "reject" | "accept" } | { kind: "reloaded"; latest: T | undefined };

export function reviewConnectorRevision<T extends Versioned | undefined>(
  draft: Draft<T>,
  event: ReviewEvent<T>,
): Draft<T> {
  if (event.kind === "reject") return { base: draft.base, review: {} };
  if (!draft.review) return draft;
  if (event.kind === "accept")
    return draft.review.latest ? { base: draft.review.latest } : draft;
  if (
    event.kind === "reloaded" &&
    event.latest &&
    (event.latest.configuration_revision ?? null) !==
      (draft.base?.configuration_revision ?? null)
  ) {
    return { base: draft.base, review: { latest: event.latest } };
  }
  return draft;
}

export function useConnectorRevision<T extends Versioned | undefined>(
  initial: T,
  reload: () => Promise<T | undefined>,
) {
  const [draft, setDraft] = useState<Draft<T>>({ base: initial });
  const dispatch = (event: ReviewEvent<T>) =>
    setDraft((current) => reviewConnectorRevision(current, event));
  const reloadAction = useAction();
  return {
    ...draft,
    reject: () => dispatch({ kind: "reject" }),
    reload: () =>
      void reloadAction.run(async () =>
        dispatch({ kind: "reloaded", latest: await reload() }),
      ),
    reloadAction,
    accept: () => dispatch({ kind: "accept" }),
  };
}

export function RevisionReview<T extends Versioned | undefined>({
  draft,
  describe,
}: {
  draft: ReturnType<typeof useConnectorRevision<T>>;
  describe: (_latest: NonNullable<T>) => ReactNode;
}) {
  const { t } = useLocale();
  if (!draft.review) return null;
  return (
    <div className="stack">
      <p role="status">{t("connectors.revisionConflict")}</p>
      <ErrorState error={draft.reloadAction.error} />
      {draft.review.latest ? (
        <>
          {describe(draft.review.latest)}
          <Button onClick={draft.accept}>
            {t("connectors.acceptRevision")}
          </Button>
        </>
      ) : (
        <Button pending={draft.reloadAction.pending} onClick={draft.reload}>
          {t("connectors.reloadRevision")}
        </Button>
      )}
    </div>
  );
}
