import { workspaceKey } from "./query-keys.ts";
import { pageApiPath } from "./page-paths";
import { ApiError, checkApiResult, sessionProof, type Schema } from "./session";

export type PagesScope = {
  org: string;
  workspace: string;
  account: string;
  basePath: string;
};

export type PageSummary = Schema<"PageSummary">;
export type PageLimits = Schema<"PageLimits">;
export type PublishReceipt = Schema<"PagePublishResponse">;
export type ConfigureReceipt = Schema<"PageConfigureResponse">;
export type PublishInput = Omit<
  Schema<"PagePublishRequest">,
  "organization_id" | "workspace_id"
>;
export type ConfigureInput = Omit<
  Schema<"PageConfigureRequest">,
  "organization_id" | "workspace_id"
>;

export const pagesKey = (scope: PagesScope, resource?: "list" | "limits") =>
  workspaceKey(scope, "hosted-pages", resource, { basePath: scope.basePath });

export function hostedPagesPath(
  capabilities: readonly Schema<"ApiCapability">[] = [],
) {
  const advertised = capabilities.find(({ id }) => id === "hosted_pages");
  return advertised && pageApiPath(advertised.base_path);
}

function scopeIds({ org, workspace }: PagesScope) {
  return { organization_id: org, workspace_id: workspace };
}

function pageRequest(scope: PagesScope) {
  const proof = sessionProof(scope.account, {
    org: scope.org,
    workspace: scope.workspace,
  });
  const basePath = pageApiPath(scope.basePath);
  if (!basePath) throw new ApiError(502);
  return async function request<T>(
    method: "GET" | "POST" | "PATCH",
    suffix: string,
    body?: unknown,
    query?: URLSearchParams,
    signal?: AbortSignal,
  ) {
    const headers = proof();
    const response = await fetch(
      `${basePath}${suffix}${query ? `?${query}` : ""}`,
      {
        method,
        credentials: "same-origin",
        redirect: "error",
        cache: "no-store",
        ...(body === undefined
          ? {}
          : {
              body: JSON.stringify(body),
              headers: { ...headers, "content-type": "application/json" },
            }),
        ...(signal ? { signal } : {}),
      },
    );
    const payload = (await response.json().catch(() => undefined)) as unknown;
    proof();
    checkApiResult({ response, error: payload });
    if (!payload || typeof payload !== "object") throw new ApiError(502);
    return { status: response.status, body: payload as T };
  };
}

export async function listPages(
  scope: PagesScope,
  cursor?: string,
  signal?: AbortSignal,
  limit?: number,
) {
  const query = new URLSearchParams(scopeIds(scope));
  if (cursor) query.set("cursor", cursor);
  if (limit !== undefined) query.set("limit", String(limit));
  const request = pageRequest(scope);
  return (
    await request<Schema<"PagesListResponse">>(
      "GET",
      "",
      undefined,
      query,
      signal,
    )
  ).body;
}

export async function publishPage(
  scope: PagesScope,
  input: PublishInput | string,
  onProcessing: (_receipt: PublishReceipt) => void,
) {
  const request = pageRequest(scope);
  const key = typeof input === "string" ? input : input.request_key;
  const resume = () =>
    request<PublishReceipt>("POST", "/publish/resume", {
      ...scopeIds(scope),
      request_key: key,
    } satisfies Schema<"PagePublishResumeRequest">);
  let result =
    typeof input === "string"
      ? await resume()
      : await request<PublishReceipt>("POST", "/publish", {
          ...input,
          ...scopeIds(scope),
        });
  for (let attempt = 0; ; attempt++) {
    const { body, status } = result;
    if (body.request_key !== key) throw new ApiError(502);
    if (
      (status === 200 && body.status === "published" && body.page) ||
      (status === 202 && body.status === "projecting" && body.page)
    )
      return body;
    if (
      status !== 202 ||
      body.status !== "processing" ||
      body.generated_access
    ) {
      throw new ApiError(502);
    }
    onProcessing(body);
    if (attempt === 64) return body;
    await new Promise<void>((resolve) =>
      setTimeout(resolve, Math.min(125 * 2 ** attempt, 1000)),
    );
    result = await resume();
  }
}

export async function configurePage(
  scope: PagesScope,
  pageId: string,
  input: ConfigureInput,
) {
  return (
    await pageRequest(scope)<ConfigureReceipt>(
      "PATCH",
      `/${encodeURIComponent(pageId)}`,
      {
        ...input,
        ...scopeIds(scope),
      },
    )
  ).body;
}

export async function unpublishPages(scope: PagesScope, pageIds: string[]) {
  const request = pageRequest(scope);
  return (
    await request<Schema<"PageUnpublishResponse">>("POST", "/unpublish", {
      ...scopeIds(scope),
      page_ids: pageIds,
    } satisfies Schema<"PageUnpublishRequest">)
  ).body;
}
