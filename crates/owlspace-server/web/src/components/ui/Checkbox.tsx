import type { InputHTMLAttributes } from "react";
import { useFieldLabel } from "./Field";

export function Checkbox({
  className = "",
  ...props
}: Omit<InputHTMLAttributes<HTMLInputElement>, "type" | "role">) {
  const label = useFieldLabel();
  return (
    <input
      {...label}
      {...props}
      type="checkbox"
      className={`checkbox ${className}`}
    />
  );
}
