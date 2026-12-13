import { useEffect, useState } from "react";
import { Dialog, Input, Kbd } from "./index";

export type Command = { label: string; scope: string; run: () => void };

export function CommandPalette({
  open,
  close,
  commands,
}: {
  open: boolean;
  close: () => void;
  commands: Command[];
}) {
  return (
    <Dialog open={open} close={close} title="Go to…" kind="command-palette">
      {open && <CommandSearch commands={commands} close={close} />}
    </Dialog>
  );
}

function CommandSearch({
  commands,
  close,
}: {
  commands: Command[];
  close: () => void;
}) {
  const [query, setQuery] = useState("");
  const [picked, setPicked] = useState(0);
  const matches = commands.filter(({ label, scope }) =>
    `${scope} ${label}`.toLowerCase().includes(query.trim().toLowerCase()),
  );
  const index = Math.min(picked, Math.max(matches.length - 1, 0));
  useEffect(() => {
    document
      .getElementById(`command-${index}`)
      ?.scrollIntoView({ block: "nearest" });
  }, [index]);
  const run = (command: Command) => {
    close();
    command.run();
  };
  return (
    <>
      <Input
        autoFocus
        aria-label="Search navigation"
        placeholder="Search pages and Workspaces…"
        value={query}
        onChange={(event) => {
          setQuery(event.target.value);
          setPicked(0);
        }}
        role="combobox"
        aria-expanded="true"
        aria-controls="command-results"
        aria-autocomplete="list"
        aria-activedescendant={matches.length ? `command-${index}` : undefined}
        onKeyDown={(event) => {
          if (!matches.length) return;
          if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            const delta = event.key === "ArrowDown" ? 1 : -1;
            setPicked((index + delta + matches.length) % matches.length);
          } else if (event.key === "Enter") {
            event.preventDefault();
            const command = matches[index];
            if (command) run(command);
          }
        }}
      />
      <ul
        className="command-list"
        id="command-results"
        role="listbox"
        aria-label="Navigation results"
      >
        {matches.map((command, i) => (
          <li
            key={`${command.scope}:${command.label}:${i}`}
            role="option"
            id={`command-${i}`}
            aria-selected={i === index}
            onPointerMove={() => setPicked(i)}
            onClick={() => run(command)}
          >
            <strong>{command.label}</strong>
            <small>{command.scope}</small>
          </li>
        ))}
      </ul>
      {!matches.length && <p className="muted">No matching destinations.</p>}
      <footer className="row muted">
        <Kbd>↑</Kbd>
        <Kbd>↓</Kbd> Navigate <Kbd>Enter</Kbd> Open
      </footer>
    </>
  );
}
