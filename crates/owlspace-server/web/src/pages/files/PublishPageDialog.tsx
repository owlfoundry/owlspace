import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useContext, useEffect, useRef, useState } from "react";
import { canonicalFilePath, type PickedFile } from "../../api/file-paths";
import {
  listFolderFiles,
  publishFile,
  spaceFileManifest,
  type FileUploadAttempt,
} from "../../api/files";
import { formatBytes } from "../../api/format";
import {
  checkPagePlan,
  initialPublishTtl,
  localPageSelection,
  pageManifestDigest,
  type PagePlan,
} from "../../api/page-preflight";
import { workspacePageSource } from "../../api/page-paths";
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
import { ApiError, sessionProof, type Schema } from "../../api/session";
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
import { OrganizationLimitAction } from "../../components/ui/Surface";
import { copyText } from "../../components/ui/clipboard";
import { useLocale } from "../../i18n/provider";
import { ValidationError } from "../../i18n/validation-error.ts";
import { refreshSpaceDrive } from "./model";
import { runFileQueue } from "./UploadQueue";
import { RememberStaging } from "./StagingCleanup";

export type PublishSource =
  | { path: string; kind: Schema<"PageKind">; directory?: boolean }
  | { local: PickedFile[]; skipped?: string[] };
type SourceEntry = {
  path: string;
  bytes: number;
  file?: File;
  versionId?: string;
};
type ReadySource = PagePlan<SourceEntry> & {
  name: string;
  directory: boolean;
  local: boolean;
};
type EditorTarget =
  | {
      source: ReadySource;
      replacing: PageSummary | undefined;
      domain: string | undefined;
    }
  | { page: PageSummary };

async function prepareSource(
  scope: PagesScope,
  source: PublishSource,
  limits: PageLimits,
  signal: AbortSignal,
): Promise<ReadySource> {
  if ("local" in source) {
    const local = localPageSelection(source.local);
    const plan = checkPagePlan(local.entries, local.directory, limits);
    return {
      ...plan,
      skipped: [
        ...new Set([...plan.skipped, ...(source.skipped ?? [])]),
      ].sort(),
      name: local.name,
      directory: local.directory,
      local: true,
    };
  }
  const directory = source.directory === true;
  const listing = directory
    ? await listFolderFiles(scope, source.path, 10_000, signal)
    : undefined;
  if (directory && !listing)
    throw new ValidationError("validation.pageFileLimit");
  const prefix = directory ? `${source.path}/` : "";
  const selected = checkPagePlan(
    (listing?.map((file) => file.canonical_path) ?? [source.path]).map(
      (path) => ({
        path: path.slice(prefix.length),
        bytes: 0,
        canonical: path,
      }),
    ),
    directory,
    limits,
  );
  const { items } = await spaceFileManifest(
    scope,
    selected.entries.map(({ canonical }) => canonical),
    signal,
  );
  if (items.length !== selected.entries.length)
    throw new ValidationError("validation.pageSourceChanged");
  const files = items.map((entry) => {
    const current = entry.current_version;
    if (!current) throw new ValidationError("validation.pageSourceChanged");
    return {
      path: entry.canonical_path.slice(prefix.length),
      bytes: current.size_bytes,
      versionId: current.version_id,
    };
  });
  return {
    ...checkPagePlan(files, directory, limits),
    skipped: selected.skipped,
    name: source.path,
    directory,
    local: false,
  };
}

function destinationDomain(page: PageSummary | undefined, exact: boolean) {
  if (!page) return undefined;
  try {
    const { hostname } = new URL(page.url);
    const [first, ...rest] = hostname.split(".");
    return exact || !first?.endsWith(page.slug) || !rest.length
      ? hostname
      : `*.${rest.join(".")}`;
  } catch {
    return undefined;
  }
}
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

const pageLimitKeys = (scope: PagesScope) => [
  pagesKey(scope, "limits"),
  pagesKey(scope, "list"),
];

export function HostedPageLimitAction({
  scope,
  limits,
  context,
}: {
  scope: PagesScope;
  limits: PageLimits;
  context: "pages_ttl" | "pages_count";
}) {
  return (
    <OrganizationLimitAction
      org={scope.org}
      context={context}
      manageUrl={limits.manage_url}
      refreshKeys={pageLimitKeys(scope)}
      explain
    />
  );
}

export function PublishPageDialog({
  scope,
  source,
  replacing,
  close,
}: {
  scope: PagesScope;
  source: PublishSource;
  replacing?: PageSummary | undefined;
  close: () => void;
}) {
  const { t } = useLocale();
  const query = useQuery({
    queryKey: pagesKey(scope, "limits"),
    meta: { clearOnAccessLoss: true },
    queryFn: ({ signal }) => listPages(scope, undefined, signal, 1),
  });
  const data = readable(query);
  if (!data) {
    return (
      <Dialog
        open
        title={t(replacing ? "pages.updateContent" : "pages.publish")}
        close={close}
      >
        {query.isPending && <Skeleton label={t("pages.loading")} />}
        <ErrorState error={query.error} again={() => void query.refetch()} />
      </Dialog>
    );
  }
  return (
    <PagePreflight
      scope={scope}
      source={source}
      replacing={replacing}
      limits={data.limits}
      domain={destinationDomain(replacing ?? data.items[0], !!replacing)}
      close={close}
    />
  );
}

function PagePreflight({
  scope,
  source,
  replacing,
  limits,
  domain,
  close,
}: {
  scope: PagesScope;
  source: PublishSource;
  replacing: PageSummary | undefined;
  limits: PageLimits;
  domain: string | undefined;
  close: () => void;
}) {
  const { t } = useLocale();
  const [review] = useState(() => ({ scope, source, limits }));
  const [ready, setReady] = useState<ReadySource>();
  const [error, setError] = useState<unknown>();
  useEffect(() => {
    const controller = new AbortController();
    void prepareSource(
      review.scope,
      review.source,
      review.limits,
      controller.signal,
    )
      .then((result) => {
        if (!controller.signal.aborted) setReady(result);
      })
      .catch((error: unknown) => {
        if (!controller.signal.aborted) setError(error);
      });
    return () => controller.abort();
  }, [review]);
  if (ready)
    return (
      <PageEditor
        scope={scope}
        target={{ source: ready, replacing, domain }}
        limits={limits}
        close={close}
      />
    );
  return (
    <Dialog
      open
      title={t(replacing ? "pages.updateContent" : "pages.publish")}
      close={close}
    >
      {error ? (
        <ErrorState error={error} />
      ) : (
        <Skeleton label={t("pages.loading")} />
      )}
    </Dialog>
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
  const rememberStaging = useContext(RememberStaging);
  const queryClient = useQueryClient();
  const action = useAction();
  const page = "page" in target ? target.page : undefined;
  const replacing = "source" in target ? target.replacing : undefined;
  const baseline = page ?? replacing;
  const kind = "source" in target ? target.source.kind : target.page.kind;
  const [visibility, setVisibility] = useState<Visibility>(
    baseline?.visibility ?? "private",
  );
  const [slug, setSlug] = useState("");
  const [password, setPassword] = useState("");
  const [rotate, setRotate] = useState(false);
  const [spa, setSpa] = useState(baseline?.spa_fallback ?? false);
  const [ttl, setTtl] = useState<Ttl | "">(
    page ? "" : initialPublishTtl(limits.ttl_options, replacing?.ttl_preset),
  );
  const [progress, setProgress] = useState<PublishReceipt>();
  const [unconfirmed, setUnconfirmed] = useState<string>();
  const resumeKey = progress?.request_key ?? unconfirmed;
  const [receipt, setReceipt] = useState<Receipt>();
  const configureRequestKey = useRef<string>(undefined);
  const [stagingKey] = useState(() => crypto.randomUUID());
  const staged = useRef(new Map<string, Schema<"SpaceFileVersion">>());
  const uploadKeys = useRef(new Map<string, FileUploadAttempt>());
  const [stagedCount, setStagedCount] = useState(0);
  const drive = {
    scope: "workspace",
    org: scope.org,
    workspace: scope.workspace,
  } as const;
  const transfer = useRef<AbortController>(undefined);
  useEffect(() => () => transfer.current?.abort(), []);
  function editField<T>(current: T, next: T, set: (_value: T) => void) {
    if (current === next) return;
    configureRequestKey.current = undefined;
    set(next);
  }
  const title = t(
    page
      ? "pages.configure"
      : replacing
        ? "pages.updateContent"
        : "pages.publish",
  );
  const privatePage = visibility === "private";
  function visibilityAtCapacity(value: Visibility) {
    const { current, limit } = limits.counts[value];
    return baseline?.visibility !== value && current >= limit;
  }
  const allowsVisibility = (value: Visibility) =>
    baseline?.visibility === value ||
    (limits.can_publish[value] && !visibilityAtCapacity(value));
  const atCapacity = visibilityAtCapacity(visibility);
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
    if (!resumeKey && (!allowsVisibility(visibility) || !allowsTtl || !changed))
      return;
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
        const source = target.source;
        let request: PublishInput | string;
        if (resumeKey) request = resumeKey;
        else {
          checkPagePlan(source.entries, source.directory, limits);
          const root = `pages/${stagingKey}`;
          const prefix = source.local
            ? `${root}/`
            : source.directory
              ? `${source.name}/`
              : "";
          const paths = source.entries.map((entry) =>
            canonicalFilePath(`${prefix}${entry.path}`),
          );
          const proof = sessionProof(scope.account, {
            org: scope.org,
            workspace: scope.workspace,
          });
          if (source.local) {
            const controller = new AbortController();
            transfer.current = controller;
            let failed: unknown;
            try {
              await runFileQueue(
                source.entries.map((entry, index) => ({
                  entry,
                  path: paths[index]!,
                })),
                source.entries.some((file) => file.bytes > 32 * 1024 * 1024)
                  ? 2
                  : 4,
                async ({ entry, path }) => {
                  if (
                    failed ||
                    staged.current.has(path) ||
                    controller.signal.aborted
                  )
                    return;
                  try {
                    proof();
                    const key = uploadKeys.current.get(path) ?? {
                      operationId: crypto.randomUUID(),
                    };
                    uploadKeys.current.set(path, key);
                    const committed = await publishFile(
                      scope,
                      scope.account,
                      path,
                      0,
                      entry.file!,
                      key,
                      { signal: controller.signal },
                    );
                    staged.current.set(path, committed);
                    setStagedCount(staged.current.size);
                  } catch (error) {
                    failed ??= error;
                  }
                },
              );
            } finally {
              transfer.current = undefined;
              void refreshSpaceDrive(drive);
            }
            if (failed) throw failed;
            controller.signal.throwIfAborted();
          }
          proof();
          // The Pages service owns discovery of committed Markdown's relative assets.
          const implicitMarkdown = !source.local && kind === "markdown";
          const expected_manifest_digest = implicitMarkdown
            ? undefined
            : await pageManifestDigest(
                source.entries.map((entry, index) => {
                  const path = paths[index]!;
                  return [
                    path,
                    entry.versionId ?? staged.current.get(path)!.version_id,
                  ];
                }),
              );
          request = {
            request_key: crypto.randomUUID(),
            source_space_path: workspacePageSource(
              scope.workspace,
              source.directory
                ? `${source.local ? root : source.name}/`
                : paths[0]!,
            ),
            ...(expected_manifest_digest && {
              source_space_paths: paths.map((path) =>
                workspacePageSource(scope.workspace, path),
              ),
              expected_manifest_digest,
            }),
            kind,
            ...(replacing
              ? { page_id: replacing.page_id }
              : slug.trim()
                ? { slug: slug.trim() }
                : {}),
            visibility,
            ...(!replacing && privatePage && password ? { password } : {}),
            ttl_preset: ttl as Ttl,
            spa_fallback: kind === "website" && spa,
          };
        }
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
      rememberStaging(staged.current.values());
      setReceipt(result);
      void queryClient.invalidateQueries({ queryKey: pagesKey(scope) });
    });
  }

  return (
    <Dialog open title={title} close={close} dismissible={!action.pending}>
      {receipt ? (
        <PageReceipt
          receipt={receipt}
          close={close}
          stagingAvailable={staged.current.size > 0}
        />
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
              {"source" in target ? target.source.name : target.page.slug}
            </bdi>
          </p>
          {!resumeKey && (
            <fieldset className="pages-fields" disabled={action.pending}>
              {"source" in target && (
                <div className="stack">
                  <dl className="collab-facts">
                    <dt>{t("pages.targetDomain")}</dt>
                    <dd>
                      <bdi>{target.domain ?? t("pages.domainAssigned")}</bdi>
                    </dd>
                    <dt>{t("pages.reviewFiles")}</dt>
                    <dd>
                      {t("fileQueue.count", {
                        count: target.source.entries.length,
                      })}{" "}
                      · {formatBytes(target.source.bytes, locale)}
                    </dd>
                    <dt>{t("pages.kind")}</dt>
                    <dd>
                      {t(
                        kind === "markdown"
                          ? "pages.markdown"
                          : "pages.website",
                      )}
                    </dd>
                  </dl>
                  <p className="meta">
                    {t(
                      target.source.local
                        ? "pages.stagingCost"
                        : "pages.snapshotCost",
                    )}
                  </p>
                  {!target.source.local && kind === "markdown" && (
                    <p className="meta">{t("pages.markdownDiscovery")}</p>
                  )}
                  {target.source.skipped.length > 0 && (
                    <details>
                      <summary>
                        {t("pages.skipped", {
                          count: target.source.skipped.length,
                        })}
                      </summary>
                      <ul className="file-job-list">
                        {target.source.skipped.map((path) => (
                          <li key={path}>
                            <bdi dir="ltr">{path}</bdi>
                          </li>
                        ))}
                      </ul>
                    </details>
                  )}
                  {!replacing && (
                    <Field label={t("pages.slug")}>
                      <Input
                        value={slug}
                        onChange={(event) => setSlug(event.currentTarget.value)}
                        placeholder={t("pages.optional")}
                        autoComplete="off"
                      />
                    </Field>
                  )}
                </div>
              )}
              <div className="pages-field-pair">
                <Field label={t("pages.visibility")}>
                  <Select
                    value={visibility}
                    onValueChange={(value) =>
                      editField(visibility, value as Visibility, setVisibility)
                    }
                    disabled={action.pending || !!replacing}
                    options={[
                      {
                        value: "public",
                        label: t("pages.public"),
                        disabled: !allowsVisibility("public"),
                      },
                      {
                        value: "private",
                        label: t("pages.private"),
                        disabled: !allowsVisibility("private"),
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
                    disabled={
                      action.pending ||
                      (!!replacing && allowsTtl && ttl === replacing.ttl_preset)
                    }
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
                  {limits.ttl_options.some((option) => !option.allowed) && (
                    <div className="row collab-wrap">
                      <HostedPageLimitAction
                        scope={scope}
                        limits={limits}
                        context="pages_ttl"
                      />
                    </div>
                  )}
                </Field>
              </div>
              {atCapacity ? (
                <div className="row collab-wrap" role="status">
                  <span className="meta">
                    {t(
                      limits.counts[visibility].current > 0
                        ? "pages.freeCapacity"
                        : "pages.visibilityUnavailable",
                    )}
                  </span>
                  <HostedPageLimitAction
                    scope={scope}
                    limits={limits}
                    context="pages_count"
                  />
                </div>
              ) : (
                !allowsVisibility(visibility) && (
                  <p className="meta">{t("pages.visibilityUnavailable")}</p>
                )
              )}
              {privatePage && !replacing && (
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
              {kind === "website" && !replacing && (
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
            </fieldset>
          )}
          {"source" in target &&
            target.source.local &&
            action.pending &&
            !progress && (
              <p role="status" className="meta">
                {t("pages.stagingFiles", {
                  staged: stagedCount.toLocaleString(locale),
                  total: target.source.entries.length.toLocaleString(locale),
                })}
              </p>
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
          <ErrorState
            error={action.error}
            quotaOrg={scope.org}
            quotaRefreshKeys={pageLimitKeys(scope)}
          />
          <FormActions>
            <Button onClick={close} disabled={action.pending}>
              {t("common.cancel")}
            </Button>
            <Button
              type="submit"
              variant="primary"
              disabled={
                action.pending ||
                (!resumeKey &&
                  (!allowsVisibility(visibility) || !allowsTtl || !changed))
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

export function PageReceipt({
  receipt,
  close,
  stagingAvailable,
}: {
  receipt: Receipt;
  close: () => void;
  stagingAvailable?: boolean;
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
      {stagingAvailable && (
        <p className="meta">{t("pages.cleanupAvailable")}</p>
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
