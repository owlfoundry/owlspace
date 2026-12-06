import { useState } from "react";
import type { SiteCopy } from "../i18n/schema";
import { CheckIcon, CopyIcon } from "./Icons";

interface CliShowcaseProps {
  cli: SiteCopy["cli"];
}

export function CliShowcase({ cli }: CliShowcaseProps) {
  const [activeId, setActiveId] = useState(cli.tabs[0]?.id ?? "enroll");
  const [copied, setCopied] = useState(false);

  const activeTab = cli.tabs.find((t) => t.id === activeId) ?? cli.tabs[0];

  const handleCopy = async () => {
    if (!activeTab) return;
    try {
      await navigator.clipboard.writeText(activeTab.commands.join("\n"));
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch {
      // Ignore clipboard failures in restricted contexts.
    }
  };

  if (!activeTab) return null;

  return (
    <div className="owl-panel overflow-hidden rounded-[14px]">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-owl-border bg-owl-sidebar px-4 py-2.5">
        <div role="tablist" className="flex flex-wrap items-center gap-1">
          {cli.tabs.map((tab) => (
            <button
              key={tab.id}
              type="button"
              role="tab"
              aria-selected={tab.id === activeTab.id}
              onClick={() => {
                setActiveId(tab.id);
                setCopied(false);
              }}
              className={`rounded-md px-3 py-1.5 text-xs font-medium transition-colors duration-150 ${
                tab.id === activeTab.id
                  ? "bg-owl-surface-raised text-owl-ink"
                  : "text-owl-muted hover:text-owl-ink"
              }`}
            >
              {tab.label}
            </button>
          ))}
        </div>

        <button
          type="button"
          onClick={handleCopy}
          className="inline-flex items-center gap-1.5 rounded-md border border-owl-border bg-owl-surface px-2.5 py-1 text-xs font-medium text-owl-muted transition-colors duration-150 hover:border-owl-border-strong hover:text-owl-ink"
        >
          {copied ? (
            <>
              <CheckIcon className="h-3.5 w-3.5 text-owl-success" />
              <span className="text-owl-success">{cli.copiedLabel}</span>
            </>
          ) : (
            <>
              <CopyIcon className="h-3.5 w-3.5" />
              <span>{cli.copyLabel}</span>
            </>
          )}
        </button>
      </div>

      <div className="bg-owl-canvas/70 p-5">
        <p className="mb-4 text-xs text-owl-muted">{activeTab.caption}</p>
        <pre className="overflow-x-auto rounded-lg border border-owl-border bg-owl-sidebar p-4 font-mono text-[13px] leading-7 text-owl-ink">
          <code>
            {activeTab.commands.map((cmd, idx) => (
              <span key={idx} className="block">
                <span className="select-none text-owl-accent">$ </span>
                {cmd}
              </span>
            ))}
          </code>
        </pre>
      </div>
    </div>
  );
}
