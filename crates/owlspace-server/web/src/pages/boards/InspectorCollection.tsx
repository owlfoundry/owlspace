import { useId, useState, type ReactNode } from "react";
import { Button, Icon } from "../../components/ui";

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
  const id = useId();
  const [open, setOpen] = useState<boolean>();
  const expanded = open ?? count > 0;
  if (!count)
    return add && onAdd ? (
      <Button variant="quiet" size="sm" onClick={onAdd}>
        + {add}
      </Button>
    ) : null;
  return (
    <section className={`inspector-collection ${className}`}>
      <div className="row spread">
        <h3>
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
        </h3>
        {add && onAdd && (
          <Button variant="quiet" size="sm" aria-label={add} onClick={onAdd}>
            +
          </Button>
        )}
      </div>
      <div id={id} hidden={!expanded || count === 0}>
        {children}
      </div>
    </section>
  );
}
