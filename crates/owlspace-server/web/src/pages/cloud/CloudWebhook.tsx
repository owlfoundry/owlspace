import { ValidationError } from "../../i18n/validation-error.ts";
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { cloudOrg, cloudWebhookSecret } from "../../api/cloud";
import { api, required } from "../../api/session";
import {
  Button,
  CodeBlock,
  Dialog,
  ErrorState,
  Field,
  Input,
  Pill,
  SegmentedControl,
  ToggleSwitch,
} from "../../components/ui";
import {
  authorizedData,
  localOnly,
  VerifiedForm,
  type AuthModes,
} from "../../components/ui/Operations";
import { field } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";

export function CloudWebhook({
  path,
  modes,
  writable,
  changed,
}: {
  path: { org: string; machine_id: string };
  modes: AuthModes;
  writable: boolean;
  changed: () => void;
}) {
  const { t } = useLocale();
  const status = useQuery({
    queryKey: ["cloud-webhook", path.org, path.machine_id],
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${cloudOrg}/webhooks/{machine_id}`, {
          params: { path },
          signal,
        }),
      ),
  });
  const [edit, setEdit] = useState(false);
  const [importing, setImporting] = useState<"generate" | "import">("generate");
  const [pending, setPending] = useState(false);
  const [secret, setSecret] = useState("");
  return (
    <div className="stack cloud-detail">
      <ErrorState error={status.error} again={() => void status.refetch()} />
      {status.data && (
        <>
          <div className="row spread cloud-row">
            <Pill>
              {t(
                status.data.secret_configured
                  ? "cloud.webhookSet"
                  : "cloud.webhookMissing",
              )}
            </Pill>
            {writable && (
              <Button
                onClick={() => {
                  setImporting("generate");
                  setEdit(true);
                }}
              >
                {status.data.secret_configured
                  ? t("cloud.rotateSecret")
                  : t("cloud.configureSecret")}
              </Button>
            )}
          </div>
          <CodeBlock code={status.data.webhook_url} />
        </>
      )}
      {edit && (
        <Dialog
          open
          close={() => {
            setEdit(false);
            setSecret("");
          }}
          dismissible={!pending}
          title={t("cloud.webhookSecret")}
        >
          {secret ? (
            <>
              <p className="callout">{t("secrets.copyNow")}</p>
              <CodeBlock code={secret} />
              <Button
                onClick={() => {
                  setEdit(false);
                  setSecret("");
                }}
              >
                {t("common.done")}
              </Button>
            </>
          ) : (
            <VerifiedForm
              local={localOnly(modes)}
              label={
                importing === "generate"
                  ? t("cloudWebhook.generateSecret")
                  : t("cloudWebhook.importSecret")
              }
              onPendingChange={setPending}
              onSubmit={async (data) => {
                const input = field(data, "secret").trim();
                if (importing === "import" && !cloudWebhookSecret(input))
                  throw new ValidationError("validation.webhookSecret");
                const result = authorizedData(
                  await api.PUT(`${cloudOrg}/webhooks/{machine_id}`, {
                    params: { path },
                    body:
                      importing === "import" ? { webhook_secret: input } : {},
                  }),
                );
                setSecret(result.webhook_secret);
                void status.refetch();
                changed();
              }}
            >
              {(locked) => (
                <fieldset
                  className="operation-fieldset stack"
                  disabled={locked}
                >
                  <SegmentedControl
                    label={t("cloud.secretSource")}
                    value={importing}
                    onChange={setImporting}
                    disabled={locked}
                    options={[
                      { value: "generate", label: t("cloudWebhook.generate") },
                      { value: "import", label: t("cloudWebhook.import") },
                    ]}
                  />
                  {importing === "import" && (
                    <Field label={t("cloud.signingSecret")}>
                      <Input
                        name="secret"
                        type="password"
                        autoComplete="off"
                        required
                      />
                    </Field>
                  )}
                  {status.data?.secret_configured && (
                    <Field label={t("cloud.signingSecretReplace")}>
                      <ToggleSwitch required />
                    </Field>
                  )}
                </fieldset>
              )}
            </VerifiedForm>
          )}
        </Dialog>
      )}
    </div>
  );
}
