import { useState } from "react";
import { Button, Field, Textarea } from "../../components/ui";
import { copyText } from "../../components/ui/clipboard";
import { useLocale } from "../../i18n/provider";

export function CopyAgentInstructions({
  prompt,
  detail,
}: {
  prompt: string;
  detail: string;
}) {
  const { t } = useLocale();
  const [status, setStatus] = useState<"copied" | "failed">();
  return (
    <div className="agent-instructions">
      <div className="row operation-wrap">
        <Button
          variant="primary"
          onClick={async () => {
            setStatus(
              (await copyText(navigator, prompt)) ? "copied" : "failed",
            );
          }}
        >
          {t("runtime.copyToAgent")}
        </Button>
        <span className="muted" role="status">
          {status === "copied"
            ? t("common.copied")
            : status === "failed"
              ? t("common.copyFailed")
              : ""}
        </span>
      </div>
      <p className="muted">{detail}</p>
      {status === "failed" && (
        <Field label={t("runtime.agentInstructions")}>
          <Textarea dir="ltr" readOnly value={prompt} />
        </Field>
      )}
    </div>
  );
}
