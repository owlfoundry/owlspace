import type { ComponentProps } from "react";

type PageProps = ComponentProps<"div">;

export function CanvasPage({ className = "", ...props }: PageProps) {
  return <div {...props} className={`canvas-page ${className}`} />;
}

export function ListPage({ className = "", ...props }: PageProps) {
  return <div {...props} className={`list-page ${className}`} />;
}

export function SettingsPage({ className = "", ...props }: PageProps) {
  return <div {...props} className={`settings-page ${className}`} />;
}
