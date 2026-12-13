import { useLocale } from "../../i18n/provider";

export function SurfaceSkeleton({
  kind,
  label,
}: {
  kind: "board" | "timeline" | "settings" | "list";
  label?: string;
}) {
  const { t } = useLocale();
  return (
    <div className={`surface-skeleton surface-skeleton--${kind}`} role="status">
      <span className="sr-only">{label ?? t("common.loading")}</span>
      {[0, 1, 2].map((index) => (
        <div className="surface-placeholder" key={index} aria-hidden="true">
          <i />
          <div>
            <b />
            <b />
            {kind !== "list" && <b />}
          </div>
        </div>
      ))}
    </div>
  );
}

export function RefreshCue({ active }: { active: boolean }) {
  const { t } = useLocale();
  return (
    <div className="refresh-cue" aria-live="polite">
      {active ? t("common.refreshing") : ""}
    </div>
  );
}
