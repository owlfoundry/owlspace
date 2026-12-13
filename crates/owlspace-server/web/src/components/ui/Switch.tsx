import type { InputHTMLAttributes } from "react";
import { useFieldLabel } from "./Field";

export function ToggleSwitch({
  className = "",
  ...props
}: Omit<InputHTMLAttributes<HTMLInputElement>, "type" | "role">) {
  const field = useFieldLabel();
  return (
    <input
      {...field}
      {...props}
      className={`toggle-switch ${className}`}
      type="checkbox"
      role="switch"
    />
  );
}
