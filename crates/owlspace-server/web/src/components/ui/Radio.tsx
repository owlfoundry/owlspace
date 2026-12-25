import type { ComponentPropsWithRef } from "react";
import { useFieldLabel } from "./Field";

export function Radio({
  className = "",
  ...props
}: Omit<ComponentPropsWithRef<"input">, "type" | "role">) {
  const label = useFieldLabel();
  return (
    <input
      {...label}
      {...props}
      type="radio"
      className={`radio ${className}`}
    />
  );
}
