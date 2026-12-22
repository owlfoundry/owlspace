import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { pageManagementHref, workspacePageSource } from "../../api/page-paths";
import {
  configurePage,
  listPages,
  pagesKey,
  publishPage,
  type ConfigureInput,
  type ConfigureReceipt,
  type PageLimits,
  type PagesScope,
  type PageSummary,
  type PublishInput,
  type PublishReceipt,
} from "../../api/pages";
import { ApiError, type Schema } from "../../api/session";
import { readable } from "../../api/workspace";
import {
  Button,
  Checkbox,
  Dialog,
  ErrorState,
  Field,
  FormActions,
  Input,
  Pill,
  Select,
  Skeleton,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { copyText } from "../../components/ui/clipboard";
import { useLocale } from "../../i18n/provider";

export type PublishSource = { path: string; kind: Schema<"PageKind"> };

type EditorTarget = { source: PublishSource } | { page: PageSummary };
type Receipt = PublishReceipt | ConfigureReceipt;
type Ttl = Schema<"PageTtlPreset">;
type Visibility = Schema<"PageVisibility">;

const ttlLabels = {
  "1d": "pages.ttl1d",
  "7d": "pages.ttl7d",
  "30d": "pages.ttl30d",
  "90d": "pages.ttl90d",
  never: "pages.never",
} as const satisfies Record<Ttl, string>;

export function ManagementLink({ url }: { url?: string | null | undefined }) {
  const { t } = useLocale();
  const href = pageManagementHref(url);
  return href ? <a href={href}>{t("pages.manageLimits")}</a> : null;
}

export function PublishPageDialog({
  scope,
  source,
  close,
}: {
  scope: PagesScope;
  source: PublishSource;
  close: () => void;
}) {
  const { t } = useLocale();
  const query = useQuery({
    queryKey: [...pagesKey(scope), "limits"],
    meta: { clearOnAccessLoss: true },
    queryFn: ({ signal }) => listPages(scope, undefined, signal, 1),
  });
  const data = readable(query);
  if (!data) {
    return (
      <Dialog open title={t("pages.publish")} close={close}>
        {query.isPending && <Skeleton label={t("pages.loading")} />}
        <ErrorState error={query.error} again={() => void query.refetch()} />
      </Dialog>
    );
  }
  return (
    <PageEditor
      scope={scope}
      target={{ source }}
      limits={data.limits}
      close={close}
    />
  );
}

export function ConfigurePageDialog({
  scope,
  page,
  limits,
  close,
}: {
  scope: PagesScope;
  page: PageSummary;
  limits: PageLimits;
  close: () => void;
}) {
  return (
    <PageEditor scope={scope} target={{ page }} limits={limits} close={close} />
  );
}

function PageEditor({
  scope,
  target,
  limits,
  close,
}: {
  scope: PagesScope;
  target: EditorTarget;
  limits: PageLimits;
  close: () => void;
}) {
  const { t, locale } = useLocale();
  const queryClient = useQueryClient();
  const action = useAction();
  const page = "page" in target ? target.page : undefined;
  const [kind, setKind] = useState(
    "source" in target ? target.source.kind : target.page.kind,
  );
  const [visibility, setVisibility] = useState<Visibility>(
    page?.visibility ?? (limits.can_publish.public ? "public" : "private"),
  );
  const [slug, setSlug] = useState("");
  const [password, setPassword] = useState("");
  const [rotate, setRotate] = useState(false);
  const [spa, setSpa] = useState(page?.spa_fallback ?? false);
  const [ttl, setTtl] = useState<Ttl | "">(
    page ? "" : (limits.ttl_options.find((item) => item.allowed)?.preset ?? ""),
  );
  const [progress, setProgress] = useState<PublishReceipt>();
  const [unconfirmed, setUnconfirmed] = useState<string>();
  const resumeKey = progress?.request_key ?? unconfirmed;
  const [receipt, setReceipt] = useState<Receipt>();
  const configureRequestKey = useRef<string>(undefined);
  function editField<T>(current: T, next: T, set: (_value: T) => void) {
    if (current === next) return;
    configureRequestKey.current = undefined;
    set(next);
  }
  const title = t(page ? "pages.configure" : "pages.publish");
  const privatePage = visibility === "private";
  const allowsVisibility = page !== undefined || limits.can_publish[visibility];
  const allowsTtl =
    (Boolean(page) && !ttl) ||
    limits.ttl_options.some((item) => item.preset === ttl && item.allowed);
  const changed =
    !page ||
    ttl ||
    spa !== page.spa_fallback ||
    visibility !== page.visibility ||
    (privatePage && (password || rotate));

  function submit() {
    if (!resumeKey && (!allowsVisibility || !allowsTtl || !changed)) return;
    void action.run(async () => {
      let result: Receipt;
      if ("page" in target) {
        const request: ConfigureInput = {
          request_key: (configureRequestKey.current ??= crypto.randomUUID()),
          ...(visibility !== target.page.visibility ? { visibility } : {}),
          ...(privatePage && password ? { password } : {}),
          ...(privatePage && rotate ? { rotate_password: true } : {}),
          ...(ttl ? { ttl_preset: ttl } : {}),
          ...(spa !== target.page.spa_fallback ? { spa_fallback: spa } : {}),
        };
        result = await configurePage(scope, target.page.page_id, request);
      } else {
        const request: PublishInput | string = resumeKey ?? {
          request_key: crypto.randomUUID(),
          source_space_path: workspacePageSource(
            scope.workspace,
            target.source.path,
          ),
          kind,
          ...(slug.trim() ? { slug: slug.trim() } : {}),
          visibility,
          ...(privatePage && password ? { password } : {}),
          ttl_preset: ttl as Ttl,
          spa_fallback: kind === "website" && spa,
        };
        try {
          result = await publishPage(scope, request, (update) => {
            setPassword("");
            setProgress(update);
          });
        } catch (error) {
          if (
            typeof request !== "string" &&
            (error instanceof TypeError ||
              (error instanceof ApiError && error.status >= 500))
          ) {
            // The POST may have committed. A continuation sends only the original key.
            setPassword("");
            setUnconfirmed(request.request_key);
          }
          throw error;
        }
        if (result.status === "processing") return;
      }
      setPassword("");
      setReceipt(result);
      void queryClient.invalidateQueries({ queryKey: pagesKey(scope) });
    });
  }

  return (
    <Dialog open title={title} close={close} dismissible={!action.pending}>
      {receipt ? (
        <PageReceipt receipt={receipt} close={close} />
      ) : (
        <form
          className="stack"
          onSubmit={(event) => {
            event.preventDefault();
            submit();
          }}
        >
          <p className="meta pages-source">
            <bdi dir="ltr">
              {"source" in target ? target.source.path : target.page.slug}
            </bdi>
          </p>
          {!resumeKey && (
            <fieldset className="pages-fields" disabled={action.pending}>
              {!page && (
                <div className="pages-field-pair">
                  <Field label={t("pages.kind")}>
                    <Select
                      value={kind}
                      onValueChange={(value) =>
                        setKind(value as Schema<"PageKind">)
                      }
                      disabled={action.pending}
                      options={[
                        { value: "markdown", label: t("pages.markdown") },
                        { value: "website", label: t("pages.website") },
                      ]}
                    />
                  </Field>
                  <Field label={t("pages.slug")}>
                    <Input
                      value={slug}
                      onChange={(event) => setSlug(event.currentTarget.value)}
                      placeholder={t("pages.optional")}
                      autoComplete="off"
                    />
                  </Field>
                </div>
              )}
              <div className="pages-field-pair">
                <Field label={t("pages.visibility")}>
                  <Select
                    value={visibility}
                    onValueChange={(value) =>
                      editField(visibility, value as Visibility, setVisibility)
                    }
                    disabled={action.pending}
                    options={[
                      {
                        value: "public",
                        label: t("pages.public"),
                        disabled: !page && !limits.can_publish.public,
                      },
                      {
                        value: "private",
                        label: t("pages.private"),
                        disabled: !page && !limits.can_publish.private,
                      },
                    ]}
                  />
                </Field>
                <Field label={t("pages.lifetime")}>
                  <Select
                    value={ttl}
                    onValueChange={(value) =>
                      editField(ttl, value as Ttl | "", setTtl)
                    }
                    disabled={action.pending}
                    options={[
                      ...(page
                        ? [{ value: "", label: t("pages.keepExpiry") }]
                        : []),
                      ...limits.ttl_options.map((option) => ({
                        value: option.preset,
                        label: t(ttlLabels[option.preset]),
                        disabled: !option.allowed,
                        ...(option.badge
                          ? {
                              presentation: (
                                <span className="pages-ttl-label">
                                  {t(ttlLabels[option.preset])}
                                  <Pill>{option.badge}</Pill>
                                </span>
                              ),
                            }
                          : {}),
                      })),
                    ]}
                  />
                </Field>
              </div>
              {privatePage && (
                <>
                  <Field
                    label={t("pages.passphrase")}
                    hint={t(
                      page?.visibility === "private"
                        ? "pages.passwordKeep"
                        : "pages.passwordAuto",
                    )}
                  >
                    <Input
                      type="password"
                      autoComplete="new-password"
                      value={password}
                      onChange={(event) =>
                        editField(
                          password,
                          event.currentTarget.value,
                          setPassword,
                        )
                      }
                    />
                  </Field>
                  {page?.visibility === "private" && (
                    <label className="row">
                      <Checkbox
                        checked={rotate}
                        onChange={(event) =>
                          editField(
                            rotate,
                            event.currentTarget.checked,
                            setRotate,
                          )
                        }
                      />
                      {t("pages.rotate")}
                    </label>
                  )}
                </>
              )}
              {kind === "website" && (
                <label className="row">
                  <Checkbox
                    checked={spa}
                    onChange={(event) =>
                      editField(spa, event.currentTarget.checked, setSpa)
                    }
                  />
                  {t("pages.spa")}
                </label>
              )}
              <ManagementLink url={limits.manage_url} />
              {!allowsVisibility && (
                <p className="meta">{t("pages.visibilityUnavailable")}</p>
              )}
            </fieldset>
          )}
          {progress && (
            <p className="meta" role="status">
              {progress.staged_files != null && progress.total_files != null
                ? t("pages.stagingFiles", {
                    staged: progress.staged_files.toLocaleString(locale),
                    total: progress.total_files.toLocaleString(locale),
                  })
                : t("pages.processing")}
            </p>
          )}
          {unconfirmed && !progress && (
            <p className="meta" role="status">
              {t("pages.publishUnconfirmed")}
            </p>
          )}
          <ErrorState error={action.error} />
          <FormActions>
            <Button onClick={close} disabled={action.pending}>
              {t("common.cancel")}
            </Button>
            <Button
              type="submit"
              variant="primary"
              disabled={
                action.pending ||
                (!resumeKey && (!allowsVisibility || !allowsTtl || !changed))
              }
            >
              {action.pending
                ? t("pages.working")
                : resumeKey
                  ? t("pages.continue")
                  : page
                    ? t("common.save")
                    : title}
            </Button>
          </FormActions>
        </form>
      )}
    </Dialog>
  );
}

function PageReceipt({
  receipt,
  close,
}: {
  receipt: Receipt;
  close: () => void;
}) {
  const { t } = useLocale();
  return (
    <div className="stack">
      <p role="status">
        {t(
          receipt.status === "projecting"
            ? "pages.projectingReceipt"
            : receipt.status === "updated"
              ? "pages.updatedReceipt"
              : "pages.publishedReceipt",
        )}
      </p>
      {receipt.generated_access && (
        <>
          <p className="meta">{t("pages.oneTimeAccess")}</p>
          <Field label={t("pages.shareLink")}>
            <div className="pages-share">
              <Input
                value={receipt.generated_access.share_url}
                readOnly
                dir="ltr"
              />
              <CopyPageLink url={receipt.generated_access.share_url} />
            </div>
          </Field>
          <Field label={t("pages.passphrase")}>
            <div className="pages-share">
              <Input
                value={receipt.generated_access.passphrase}
                readOnly
                dir="ltr"
              />
              <CopyPageValue
                value={receipt.generated_access.passphrase}
                label="common.copy"
              />
            </div>
          </Field>
        </>
      )}
      <FormActions>
        <Button variant="primary" onClick={close}>
          {t("common.done")}
        </Button>
      </FormActions>
    </div>
  );
}

export function CopyPageLink({ url }: { url: string }) {
  return <CopyPageValue value={url} label="pages.copyLink" />;
}

function CopyPageValue({
  value,
  label,
}: {
  value: string;
  label: "common.copy" | "pages.copyLink";
}) {
  const { t } = useLocale();
  const [copied, setCopied] = useState<boolean>();
  return (
    <Button
      variant="quiet"
      onClick={async () => setCopied(await copyText(navigator, value))}
    >
      {t(
        copied === undefined
          ? label
          : copied
            ? "common.copied"
            : "common.copyFailed",
      )}
    </Button>
  );
}
