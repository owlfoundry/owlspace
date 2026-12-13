import { useId, useState, type ReactNode } from "react";
import { Button, Icon } from "../../components/ui";
import { useLocale } from "../../i18n/provider";

export function InspectorCollection({
  title,
  count,
  children,
  add,
  onAdd,
  className = "",
}: {
  title: string;
  count: number;
  children: ReactNode;
  add?: string;
  onAdd?: (() => void) | undefined;
  className?: string;
}) {
  const { t } = useLocale();
  const id = useId();
  const [open, setOpen] = useState<boolean>();
  const expanded = open ?? count > 0;
  return (
    <section className={`inspector-collection ${className}`}>
      <div className="row spread">
        <h3>
          {count > 0 ? (
            <button
              type="button"
              className="text-button inspector-collection-title"
              aria-expanded={expanded}
              aria-controls={id}
              onClick={() => setOpen(!expanded)}
            >
              <Icon name="chevron" /> {title}{" "}
              <bdi className="meta-pill">{count}</bdi>
            </button>
          ) : (
            <span className="row">
              {title} <bdi className="meta-pill">0</bdi>
            </span>
          )}
        </h3>
        {add && onAdd && (
          <Button variant="quiet" size="sm" aria-label={add} onClick={onAdd}>
            {t("common.add")}
          </Button>
        )}
      </div>
      <div id={id} hidden={!expanded || count === 0}>
        {children}
      </div>
    </section>
  );
}
