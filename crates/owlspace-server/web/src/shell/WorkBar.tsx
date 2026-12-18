import { createContext, useContext, type ReactNode } from "react";
import { createPortal } from "react-dom";

type Bar = { title: HTMLElement | null; actions: HTMLElement | null };
export const WorkBarSlots = createContext<Bar | null>(null);

export function WorkBar({
  title,
  children,
}: {
  title?: ReactNode;
  children?: ReactNode;
}) {
  const slots = useContext(WorkBarSlots);
  return (
    <>
      {title && slots?.title ? createPortal(title, slots?.title) : null}
      {children && slots?.actions
        ? createPortal(children, slots?.actions)
        : null}
    </>
  );
}
