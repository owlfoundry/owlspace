// Only the palette can be dismissed by its own global shortcut.
export function commandPaletteShortcut(
  event: Pick<
    KeyboardEvent,
    | "key"
    | "ctrlKey"
    | "metaKey"
    | "defaultPrevented"
    | "repeat"
    | "isComposing"
  >,
  openDialogs: Iterable<string | undefined>,
) {
  return (
    !event.defaultPrevented &&
    !event.repeat &&
    !event.isComposing &&
    (event.ctrlKey || event.metaKey) &&
    event.key.toLowerCase() === "k" &&
    Array.from(openDialogs).every((kind) => kind === "command-palette")
  );
}
