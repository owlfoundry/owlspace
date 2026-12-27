import { useEffect, useId, useRef, useState } from "react";
import { Button, Field, Icon, Textarea } from "../../components/ui";
import { copyText } from "../../components/ui/clipboard";
import { useLocale } from "../../i18n/provider";
import {
  applyPromptCopyResult,
  initialPromptCopyState,
  resetCopiedFeedback,
  togglePromptPreview,
} from "./onboarding-state";

const COPIED_RESET_MS = 2500;

export function CopyAgentInstructions({
  prompt,
  detail,
  primary = true,
  expanded = false,
}: {
  prompt: string;
  detail: string;
  primary?: boolean;
  expanded?: boolean;
}) {
  const { t } = useLocale();
  const previewId = useId();
  const [state, setState] = useState(initialPromptCopyState);
  const resetTimer = useRef<ReturnType<typeof setTimeout> | undefined>(
    undefined,
  );

  useEffect(() => {
    return () => {
      if (resetTimer.current !== undefined) clearTimeout(resetTimer.current);
    };
  }, []);

  async function handleCopy() {
    if (resetTimer.current !== undefined) {
      clearTimeout(resetTimer.current);
      resetTimer.current = undefined;
    }
    const ok = await copyText(navigator, prompt);
    setState((current) => applyPromptCopyResult(current, ok));
    if (ok) {
      resetTimer.current = setTimeout(() => {
        resetTimer.current = undefined;
        setState(resetCopiedFeedback);
      }, COPIED_RESET_MS);
    }
  }

  if (expanded) {
    return (
      <section className="onboarding-panel agent-instructions agent-instructions--expanded">
        <div className="onboarding-panel-head">
          <h3>{t("runtime.copyToAgentTitle")}</h3>
        </div>
        <p className="muted onboarding-note">{detail}</p>
        <div
          id={previewId}
          className="agent-prompt-preview agent-prompt-preview--expanded"
        >
          <Textarea
            className="agent-prompt-textarea agent-prompt-textarea--expanded"
            aria-label={t("runtime.agentInstructions")}
            dir="ltr"
            readOnly
            rows={8}
            value={prompt}
          />
        </div>
        <div className="row operation-wrap agent-instructions-actions agent-instructions-actions--expanded">
          <Button
            variant={primary ? "primary" : "secondary"}
            icon={<Icon name={state.status === "copied" ? "check" : "copy"} />}
            onClick={() => void handleCopy()}
          >
            {state.status === "copied"
              ? t("common.copied")
              : t("runtime.copyToAgent")}
          </Button>
          <span className="agent-copy-feedback" role="status">
            {state.status === "copied" && (
              <span className="sr-only">{t("common.copied")}</span>
            )}
            {state.status === "failed" && (
              <span className="agent-copy-error">
                {t("runtime.copyFailedFallbackHint")}
              </span>
            )}
          </span>
        </div>
      </section>
    );
  }

  return (
    <section className="onboarding-panel agent-instructions">
      <div className="onboarding-panel-head">
        <h3>{t("runtime.copyToAgentTitle")}</h3>
      </div>
      <p className="muted onboarding-note">{detail}</p>
      <div className="row operation-wrap agent-instructions-actions">
        <Button
          variant={primary ? "primary" : "secondary"}
          icon={<Icon name={state.status === "copied" ? "check" : "copy"} />}
          onClick={() => void handleCopy()}
        >
          {state.status === "copied"
            ? t("common.copied")
            : t("runtime.copyToAgent")}
        </Button>
        <Button
          variant="quiet"
          size="sm"
          aria-expanded={state.previewOpen}
          aria-controls={previewId}
          onClick={() => setState(togglePromptPreview)}
        >
          <span>
            {state.previewOpen
              ? t("runtime.hidePrompt")
              : t("runtime.previewPrompt")}
          </span>
          <Icon
            name="chevron"
            className={
              state.previewOpen
                ? "prompt-preview-chevron prompt-preview-chevron--open"
                : "prompt-preview-chevron"
            }
          />
        </Button>
        <span className="agent-copy-feedback" role="status">
          {state.status === "copied" && (
            <span className="sr-only">{t("common.copied")}</span>
          )}
          {state.status === "failed" && (
            <span className="agent-copy-error">{t("common.copyFailed")}</span>
          )}
        </span>
      </div>
      {state.previewOpen && (
        <div id={previewId} className="agent-prompt-preview">
          <Field
            label={t("runtime.agentInstructions")}
            {...(state.status === "failed"
              ? { hint: t("runtime.copyFailedFallbackHint") }
              : {})}
          >
            <Textarea
              className="agent-prompt-textarea"
              dir="ltr"
              readOnly
              rows={7}
              value={prompt}
            />
          </Field>
        </div>
      )}
    </section>
  );
}
