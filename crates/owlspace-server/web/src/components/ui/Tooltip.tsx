import {
  cloneElement,
  useEffect,
  useId,
  useRef,
  type HTMLAttributes,
  type ReactElement,
} from "react";

// Keep the trigger's DOM position and focus behavior. The hint uses the top layer
// so a rail, scroller, or modal can never clip it or need an overflow exception.
export function Tooltip({
  text,
  describe = false,
  children,
}: {
  text: string | undefined;
  describe?: boolean;
  children: ReactElement<HTMLAttributes<HTMLElement>>;
}) {
  const id = useId();
  const tip = useRef<HTMLSpanElement>(null);
  const timer = useRef<number | undefined>(undefined);
  const overTrigger = useRef(false);
  const overTip = useRef(false);
  const focused = useRef(false);
  const clear = () => window.clearTimeout(timer.current);
  useEffect(
    () => () => {
      if (timer.current !== undefined) window.clearTimeout(timer.current);
    },
    [],
  );
  if (!text) return children;

  function close() {
    clear();
    overTip.current = false;
    if (tip.current?.matches(":popover-open")) tip.current.hidePopover();
  }
  function show(source: HTMLElement) {
    clear();
    if (tip.current?.matches(":not(:popover-open)") && source.isConnected)
      tip.current.showPopover({ source });
  }
  function dismissIfIdle() {
    clear();
    if (!overTrigger.current && !overTip.current && !focused.current)
      timer.current = window.setTimeout(close, 120);
  }

  const props = children.props;
  return (
    <>
      {cloneElement(children, {
        "aria-describedby": describe
          ? [props["aria-describedby"], id].filter(Boolean).join(" ")
          : props["aria-describedby"],
        onPointerEnter(event) {
          props.onPointerEnter?.(event);
          if (event.pointerType === "touch") return;
          overTrigger.current = true;
          const source = event.currentTarget;
          clear();
          timer.current = window.setTimeout(() => show(source), 280);
        },
        onPointerLeave(event) {
          props.onPointerLeave?.(event);
          overTrigger.current = false;
          dismissIfIdle();
        },
        onFocus(event) {
          props.onFocus?.(event);
          if (!event.target.matches(":focus-visible")) return;
          focused.current = true;
          show(event.currentTarget);
        },
        onBlur(event) {
          props.onBlur?.(event);
          focused.current = false;
          dismissIfIdle();
        },
        onClick(event) {
          close();
          props.onClick?.(event);
        },
      })}
      <span
        id={id}
        ref={tip}
        className="tooltip"
        popover="hint"
        role={describe ? "tooltip" : undefined}
        aria-hidden={!describe || undefined}
        onPointerEnter={() => {
          overTip.current = true;
          clear();
        }}
        onPointerLeave={() => {
          overTip.current = false;
          dismissIfIdle();
        }}
        onToggle={(event) => {
          if (!event.currentTarget.matches(":popover-open"))
            overTip.current = false;
        }}
      >
        {text}
      </span>
    </>
  );
}
