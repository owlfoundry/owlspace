import { api, ensureOk, required, type Schema } from "./session";
import { workspaceApi, type Scope } from "./workspace";

export async function checksum(file: File) {
  const bytes = await crypto.subtle.digest("SHA-256", await file.arrayBuffer());
  return Array.from(new Uint8Array(bytes), (byte) =>
    byte.toString(16).padStart(2, "0"),
  ).join("");
}

export async function uploadAttachmentBytes(
  file: File,
  upload: Schema<"SpaceFileUploadTarget">,
  local: () => Promise<Response>,
) {
  if (upload.kind === "local") {
    ensureOk(await local());
    return;
  }
  const url = new URL(upload.url);
  if (url.protocol !== "https:" || url.username || url.password)
    throw new Error("The upload destination is not available.");
  ensureOk(
    await fetch(url, {
      method: "PUT",
      body: file,
      credentials: "omit",
      redirect: "error",
      headers: { "x-amz-checksum-sha256": upload.checksum_sha256 },
    }),
  );
}

const attachmentApi = `${workspaceApi}/attachments/{id}` as const;
export async function downloadAttachment(scope: Scope, id: string) {
  const ticket = required(
    await api.POST(`${attachmentApi}/download`, {
      params: { path: { ...scope, id } },
    }),
  );
  const url = new URL(ticket.url, location.origin);
  if (
    url.origin !== location.origin &&
    (url.protocol !== "https:" || url.username || url.password)
  )
    throw new Error("The download destination is not available.");
  const link = document.createElement("a");
  link.href = url.href;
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
