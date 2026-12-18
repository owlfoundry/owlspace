import type { ReactNode } from "react";

export function FilterBar({
  view,
  search,
  filters,
  secondary,
}: {
  view: ReactNode;
  search: ReactNode;
  filters: ReactNode;
  secondary?: ReactNode;
}) {
  return (
    <div className="filter-bar compact-controls">
      <div className="filter-bar__query">
        {search}
        {filters}
      </div>
      <div className="filter-bar__views">
        {view}
        {secondary && <div className="filter-bar__secondary">{secondary}</div>}
      </div>
    </div>
  );
}
