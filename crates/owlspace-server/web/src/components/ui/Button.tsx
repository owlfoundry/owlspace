import type { ButtonHTMLAttributes, ReactNode } from "react";

export function Button({
  variant = "secondary",
  size = "md",
  icon,
  pending = false,
  disabled,
  children,
  className = "",
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?:
    "primary" | "secondary" | "quiet" | "quiet-danger" | "decision" | "danger";
  size?: "sm" | "md";
  icon?: ReactNode;
  pending?: boolean;
}) {
  return (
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
}
