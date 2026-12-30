import { orgKey } from "../../api/query-keys.ts";
import { accessLost, readable } from "../../api/workspace";
import { ValidationError } from "../../i18n/validation-error.ts";
import { useEffect, useState } from "react";
import { queryOptions, useQuery } from "@tanstack/react-query";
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
import { authorizedData, OperationForm } from "../../components/ui/Operations";
import { field } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";

export const cloudWebhookOptions = (path: {
  org: string;
  machine_id: string;
}) =>
  queryOptions({
    queryKey: orgKey(path.org, "cloud-webhook", "settings", {
      machineId: path.machine_id,
    }),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${cloudOrg}/webhooks/{machine_id}`, {
          params: { path },
          signal,
        }),
      ),
  });

export function CloudWebhook({
  path,

  writable,
  changed,
}: {
  path: { org: string; machine_id: string };

  writable: boolean;
  changed: () => void;
}) {
  const { t } = useLocale();
  const status = useQuery(cloudWebhookOptions(path));
  const [edit, setEdit] = useState(false);
  const [importing, setImporting] = useState<"generate" | "import">("generate");
  const [pending, setPending] = useState(false);
  const [secret, setSecret] = useState("");
  const data = readable(status);
  const denied = accessLost(status.error);
  useEffect(() => {
    if (denied || !writable) {
      setEdit(false);
      setSecret("");
    }
  }, [denied, writable]);
  return (
    <div className="stack cloud-detail">
      <ErrorState error={status.error} again={() => void status.refetch()} />
      {data && (
        <>
          <div className="row spread cloud-row">
            <Pill>
              {t(
                data.secret_configured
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
                {data.secret_configured
                  ? t("cloud.rotateSecret")
                  : t("cloud.configureSecret")}
              </Button>
            )}
          </div>
          <CodeBlock code={data.webhook_url} />
        </>
      )}
      {data && writable && edit && (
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
            <OperationForm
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
                  {data?.secret_configured && (
                    <Field label={t("cloud.signingSecretReplace")}>
                      <ToggleSwitch required />
                    </Field>
                  )}
                </fieldset>
              )}
            </OperationForm>
          )}
        </Dialog>
      )}
    </div>
  );
}
