import { useId, useRef, type ReactNode } from "react";
import { Button } from "./Button";

export function ActionMenu({
  label,
  children,
}: {
  label: string;
  children: ReactNode;
}) {
  const id = useId();
  const panel = useRef<HTMLDivElement>(null);
  return (
    <div className="action-menu">
      <Button
        size="sm"
        variant="quiet"
        aria-label={label}
        tooltip={label}
        popoverTarget={id}
      >
        ⋯
      </Button>
      <div
        className="action-menu-items"
        id={id}
        ref={panel}
        popover="auto"
        onKeyDown={(event) => {
          if (event.key === "Escape") event.stopPropagation();
        }}
        onClick={(event) => {
          if (
            event.target instanceof Element &&
            event.target.closest("button:not(:disabled), a[href]")
          )
            panel.current?.hidePopover();
        }}
      >
        {children}
      </div>
    </div>
  );
}
