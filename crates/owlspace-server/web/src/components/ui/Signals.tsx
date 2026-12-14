import type { Schema } from "../../api/session";
import { priorityLabels } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import {
  LABEL_SWATCHES,
  labelSwatch,
  validLabelHex,
  type LabelSwatch,
} from "../../lib/labelColor";

const priorities = {
  none: { swatch: "slate", path: "M4 8h8" },
  low: { swatch: "slate", path: "m4 6 4 4 4-4" },
  medium: { swatch: "blue", path: "M4 6h8M4 10h8" },
  high: { swatch: "orange", path: "m4 10 4-4 4 4" },
  urgent: { swatch: "crimson", path: "M8 3v6m0 3v.4" },
} satisfies Record<Schema<"Priority">, { swatch: LabelSwatch; path: string }>;

export function PriorityBadge({
  priority,
  compact = false,
}: {
  priority: Schema<"Priority">;
  compact?: boolean;
}) {
  const { t } = useLocale();
  const { swatch, path } = priorities[priority];
  return (
    <span
      className="pill priority-badge"
      data-swatch={swatch}
      data-compact={compact || undefined}
    >
      <svg viewBox="0 0 16 16" fill="none" aria-hidden="true">
        <path
          d={path}
          stroke="currentColor"
          strokeWidth="1.8"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
      {t(priorityLabels[priority])}
    </span>
  );
}

export function LabelTag({
  label,
}: {
  label: Pick<Schema<"Label">, "name" | "color">;
}) {
  const hex = label.color.toUpperCase();
  const bucket = labelSwatch(label.color);
  const custom = validLabelHex(label.color) && LABEL_SWATCHES[bucket] !== hex;
  return (
    <span className="pill label-tag" data-swatch={custom ? undefined : bucket}>
      {custom ? (
        <svg
          className="swatch-dot swatch-dot--custom"
          viewBox="0 0 7 7"
          aria-hidden="true"
        >
          <circle cx="3.5" cy="3.5" r="3.5" fill={hex} />
        </svg>
      ) : (
        <span className="swatch-dot" aria-hidden="true" />
      )}
      <span>{label.name}</span>
    </span>
  );
}
