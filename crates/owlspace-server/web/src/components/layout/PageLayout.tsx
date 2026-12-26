import type { ComponentProps } from "react";

export type PageWidth = "narrow" | "standard" | "fluid";

type PageShellProps = ComponentProps<"div"> & {
  width?: PageWidth;
};

export function PageShell({
  width = "standard",
  className = "",
  ...props
}: PageShellProps) {
  return (
    <div
      {...props}
      data-page-width={width}
      className={`page-shell ${className}`.trim()}
    />
  );
}

export function CanvasPage({
  className = "",
  ...props
}: ComponentProps<"div">) {
  return (
    <PageShell
      {...props}
      width="fluid"
      className={`canvas-page ${className}`.trim()}
    />
  );
}

export function ListPage({
  width = "standard",
  className = "",
  ...props
}: PageShellProps) {
  return (
    <PageShell
      {...props}
      width={width}
      className={`list-page ${className}`.trim()}
    />
  );
}

export function SettingsPage({
  width = "narrow",
  className = "",
  ...props
}: PageShellProps) {
  return (
    <PageShell
      {...props}
      width={width}
      className={`settings-page ${className}`.trim()}
    />
  );
}
