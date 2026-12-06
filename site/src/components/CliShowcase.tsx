import { useState } from "react";
import type { SiteCopy } from "../i18n/schema";
import { CheckIcon, CopyIcon } from "./Icons";
import { Button, CodeBlock } from "./ui/Primitives";

const commands = [
  "owlspace enroll https://space.example --profile studio",
  "owlspace daemon status",
  "owlspace integrate install openclaw",
  "owlspace fs ls",
];

export function CliShowcase({ cli }: { cli: SiteCopy["cli"] }) {
  const [result, setResult] = useState<"copied" | "failed" | null>(null);

  async function copyCommands() {
    try {
      await navigator.clipboard.writeText(commands.join("\n"));
      setResult("copied");
    } catch {
      setResult("failed");
    }
  }

  return (
    <>
      <CodeBlock
        label={cli.sample}
        commands={commands}
        action={
          <Button variant="quiet" onClick={copyCommands}>
            {result === "copied" ? (
              <CheckIcon className="ui-icon" />
            ) : (
              <CopyIcon className="ui-icon" />
            )}
            {result === "copied" ? cli.copied : cli.copy}
          </Button>
        }
      />
      <p
        className={result === "failed" ? "copy-error" : "sr-only"}
        role="status"
      >
        {result && cli[result]}
      </p>
    </>
  );
}
