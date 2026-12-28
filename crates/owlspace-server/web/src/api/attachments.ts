import { queryOptions } from "@tanstack/react-query";
import { ValidationError } from "../i18n/validation-error.ts";
import { api, ensureOk, required, type Schema } from "./session";
import { workspaceApi, workspaceKey, type Scope } from "./workspace";

export const attachmentUsageOptions = (scope: Scope) =>
  queryOptions({
    queryKey: workspaceKey(scope, "files", "usage"),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${workspaceApi}/usage`, {
          params: { path: scope },
          signal,
        }),
      ),
  });

export async function checksum(file: File) {
  const bytes = await crypto.subtle.digest("SHA-256", await file.arrayBuffer());
  return Array.from(new Uint8Array(bytes), (byte) =>
    byte.toString(16).padStart(2, "0"),
  ).join("");
}

export function streamingChecksum(
  file: File,
  signal?: AbortSignal,
  progress?: (_bytes: number) => void,
) {
  signal?.throwIfAborted();
  return new Promise<string>((resolve, reject) => {
    const worker = new Worker(
      new URL("./file-hash.worker.ts", import.meta.url),
      { type: "module" },
    );
    const finish = () => {
      worker.terminate();
      signal?.removeEventListener("abort", abort);
    };
    const abort = () => {
      finish();
      reject(signal?.reason);
    };
    const fail = () => {
      finish();
      reject(new ValidationError("validation.uploadUnavailable"));
    };
    signal?.addEventListener("abort", abort, { once: true });
    worker.onerror = fail;
    worker.onmessage = ({
      data,
    }: MessageEvent<{ sha256?: string; bytes?: number; error?: boolean }>) => {
      if (data.sha256) {
        finish();
        resolve(data.sha256);
      } else if (data.error) fail();
      else if (data.bytes != null) progress?.(data.bytes);
    };
    worker.postMessage(file);
  });
}

export async function uploadAttachmentBytes(
  file: File,
  upload: Schema<"SpaceFileUploadTarget">,
  local: () => Promise<Response>,
  signal?: AbortSignal,
) {
  signal?.throwIfAborted();
  if (upload.kind === "local") {
    ensureOk(await local());
    return;
  }
  const url = new URL(upload.url);
  if (!trustedTransport(url) || url.username || url.password)
    throw new ValidationError("validation.uploadUnavailable");
  ensureOk(
    await fetch(url, {
      method: "PUT",
      body: file,
      ...(signal && { signal }),
      credentials: "omit",
      redirect: "error",
      headers: { "x-amz-checksum-sha256": upload.checksum_sha256 },
    }),
  );
}

export const attachmentApi = `${workspaceApi}/attachments/{id}` as const;
export async function downloadAttachment(scope: Scope, id: string) {
  const ticket = required(
    await api.POST(`${attachmentApi}/download`, {
      params: { path: { ...scope, id } },
    }),
  );
  downloadTicket(ticket.url);
}

function trustedTransport(url: URL) {
  const loopback = (host: string) =>
    ["localhost", "127.0.0.1", "[::1]"].includes(host);
  return (
    url.protocol === "https:" ||
    (url.protocol === "http:" &&
      location.protocol === "http:" &&
      loopback(url.hostname) &&
      loopback(location.hostname))
  );
}

export function downloadTicketUrl(value: string) {
  const url = new URL(value, location.origin);
  if (
    url.origin !== location.origin &&
    (!trustedTransport(url) || url.username || url.password)
  )
    throw new ValidationError("validation.downloadUnavailable");
  return url.href;
}

export function downloadTicket(value: string) {
  const link = document.createElement("a");
  link.href = downloadTicketUrl(value);
  link.rel = "noreferrer";
  link.click();
}
export async function removeAttachment(
  scope: Scope,
  id: string,
  revision: number,
) {
  ensureOk(
    (
      await api.DELETE(attachmentApi, {
        params: {
          path: { ...scope, id },
          query: { expected_revision: revision },
        },
      })
    ).response,
  );
}

export async function attachmentPreview(scope: Scope, id: string) {
  const ticket = required(
    await api.POST(`${attachmentApi}/preview`, {
      params: { path: { ...scope, id } },
    }),
  );
  const url = new URL(ticket.url);
  if (
    !trustedTransport(url) ||
    url.username ||
    url.password ||
    url.hostname === location.hostname
  )
    throw new ValidationError("validation.previewUnavailable");
  return url.href;
}
