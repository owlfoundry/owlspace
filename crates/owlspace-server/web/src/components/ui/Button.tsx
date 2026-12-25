import type { ComponentPropsWithRef, ReactNode } from "react";
import { Tooltip } from "./Tooltip";

export function Button({
  variant = "secondary",
  size = "md",
  icon,
  pending = false,
  disabled,
  children,
  className = "",
  tooltip,
  ...props
}: ComponentPropsWithRef<"button"> & {
  variant?:
    "primary" | "secondary" | "quiet" | "quiet-danger" | "decision" | "danger";
  size?: "sm" | "md";
  icon?: ReactNode;
  pending?: boolean;
  tooltip?: string | undefined;
}) {
  const button = (
    <button
      type="button"
      {...props}
      className={`button button--${variant} button--${size} ${className}`}
      disabled={disabled || pending}
      aria-busy={pending || undefined}
    >
      {pending ? <span className="button-spinner" aria-hidden="true" /> : icon}
      {children}
    </button>
  );
  return tooltip ? <Tooltip text={tooltip}>{button}</Tooltip> : button;
}
