import { useState } from "react";
import type { SiteCopy } from "../i18n/schema";
import { CheckIcon, CopyIcon } from "./Icons";
import { Button } from "./ui/Primitives";

const command =
  "owlspace integrate connect --workspace WORKSPACE_ID --agent AGENT_ID --token CODE";

export function CliShowcase({ cli }: { cli: SiteCopy["cli"] }) {
  const [result, setResult] = useState<"copied" | "failed" | null>(null);

  async function copyCommand() {
    try {
      await navigator.clipboard.writeText(command);
      setResult("copied");
    } catch {
      setResult("failed");
    }
  }

  return (
    <div className="cli-terminal">
      <div className="cli-terminal-bar">
        <span className="cli-terminal-dots" aria-hidden="true">
          <span />
          <span />
          <span />
        </span>
        <span className="cli-terminal-label">{cli.sample}</span>
        <Button
          variant="quiet"
          className="cli-copy-button"
          data-copied={result === "copied"}
          onClick={copyCommand}
        >
          {result === "copied" ? (
            <CheckIcon className="ui-icon" />
          ) : (
            <CopyIcon className="ui-icon" />
          )}
          {result === "copied" ? cli.copied : cli.copy}
        </Button>
      </div>
      <div className="cli-terminal-body" dir="ltr">
        <pre>
          <code>
            <span className="cli-cmd-line">
              <span aria-hidden="true" className="ui-code-prompt">
                ${" "}
              </span>
              <bdi dir="ltr">{command}</bdi>
            </span>
          </code>
        </pre>
        <div className="cli-trace" aria-hidden="true">
          <p className="cli-trace-line">
            <span className="cli-trace-arrow">→</span>
            <span>Connecting wss://owlspace.app (outbound WebSocket)…</span>
          </p>
          <p className="cli-trace-line cli-trace-line--ok">
            <span className="cli-trace-dot" />
            <span>macbook-pro online · Claude Code ready</span>
          </p>
        </div>
      </div>
      <p
        className={result === "failed" ? "copy-error" : "sr-only"}
        role="status"
      >
        {result && cli[result]}
      </p>
    </div>
  );
}
