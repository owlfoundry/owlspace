import { ValidationError } from "../i18n/validation-error.ts";
import { downloadTicketUrl } from "./attachments";
import { uniqueFilePaths } from "./file-paths";
import { issueDownloadBatch } from "./files";
import type { Schema } from "./session";
import type { SpaceDriveTarget } from "./space-files-model";

export type ZipInput = { name: string; bytes: number; sha256: string };
export type ZipMessage =
  | { kind: "start"; files: ZipInput[] }
  | { kind: "urls"; urls: string[] }
  | { kind: "written" };
export type ZipReply =
  | { kind: "tickets"; from: number; end: number }
  | { kind: "chunks"; chunks: ArrayBuffer[] }
  | { kind: "progress"; completed: number; bytes: number }
  | { kind: "complete" }
  | { kind: "error"; reason: "cors" | "integrity" | "stream" };
export type ZipFile = ZipInput & Schema<"SpaceFileVersionRef">;
const blobLimit = 64 * 1024 * 1024;
const streamLimit = 2 * 1024 * 1024 * 1024;
const encoder = new TextEncoder();

type SavePicker = (_options: {
  suggestedName: string;
}) => Promise<FileSystemFileHandle>;

export function selectZipTarget(
  name: string,
): Promise<FileSystemFileHandle> | undefined {
  const picker = (window as Window & { showSaveFilePicker?: SavePicker })
    .showSaveFilePicker;
  return picker?.call(window, { suggestedName: name });
}

export async function downloadZip(
  drive: SpaceDriveTarget,
  files: ZipFile[],
  name: string,
  handle: FileSystemFileHandle | undefined,
  signal: AbortSignal,
  progress: (_completed: number, _bytes: number) => void,
) {
  const names = uniqueFilePaths(files.map((file) => file.name));
  const bytes = files.reduce((sum, file) => sum + file.bytes, 0);
  // STORE has fixed headers/trailers plus two copies of every UTF-8 name.
  const estimate =
    22 +
    bytes +
    names.reduce((sum, path) => sum + 96 + 2 * encoder.encode(path).length, 0);
  if (
    !files.length ||
    files.length > 1000 ||
    estimate > streamLimit ||
    (!handle && estimate > blobLimit)
  )
    throw new ValidationError(
      handle ? "validation.zipLimit" : "validation.zipMemoryLimit",
    );
  signal.throwIfAborted();
  const output = await handle?.createWritable();
  const cancellation = new AbortController();
  const requestSignal = AbortSignal.any([signal, cancellation.signal]);
  const chunks: ArrayBuffer[] = [];
  let outputBytes = 0;
  let worker: Worker | undefined;
  try {
    requestSignal.throwIfAborted();
    worker = new Worker(new URL("./file-zip.worker.ts", import.meta.url), {
      type: "module",
    });
    const running = worker;
    const send = (message: ZipMessage) => running.postMessage(message);
    await new Promise<void>((resolve, reject) => {
      const abort = () => reject(requestSignal.reason);
      requestSignal.addEventListener("abort", abort, { once: true });
      const fail = (error: unknown) => {
        requestSignal.removeEventListener("abort", abort);
        reject(error);
      };
      running.onerror = () => fail(new ValidationError("validation.zipStream"));
      running.onmessage = ({ data }: MessageEvent<ZipReply>) => {
        void (async () => {
          requestSignal.throwIfAborted();
          switch (data.kind) {
            case "tickets": {
              const refs = files
                .slice(data.from, data.end)
                .map(({ path_id, version_id }) => ({ path_id, version_id }));
              const result = await issueDownloadBatch(
                drive,
                refs,
                requestSignal,
              );
              if (result.downloads.length !== refs.length)
                throw new ValidationError("validation.zipStream");
              send({
                kind: "urls",
                urls: result.downloads.map(({ url }) => downloadTicketUrl(url)),
              });
              break;
            }
            case "chunks":
              for (const part of data.chunks) {
                outputBytes += part.byteLength;
                if (outputBytes > (output ? streamLimit : blobLimit))
                  throw new ValidationError(
                    output
                      ? "validation.zipLimit"
                      : "validation.zipMemoryLimit",
                  );
                if (output) await output.write(part);
                else chunks.push(part);
                requestSignal.throwIfAborted();
              }
              send({ kind: "written" });
              break;
            case "progress":
              progress(data.completed, data.bytes);
              break;
            case "complete":
              requestSignal.removeEventListener("abort", abort);
              resolve();
              break;
            case "error":
              throw new ValidationError(
                data.reason === "cors"
                  ? "validation.zipCors"
                  : data.reason === "integrity"
                    ? "validation.zipIntegrity"
                    : "validation.zipStream",
              );
          }
        })().catch(fail);
      };
      send({
        kind: "start",
        files: files.map((file, index) => ({
          name: names[index]!,
          bytes: file.bytes,
          sha256: file.sha256,
        })),
      });
    });
    requestSignal.throwIfAborted();
    if (output) await output.close();
    else {
      const url = URL.createObjectURL(
        new Blob(chunks, { type: "application/zip" }),
      );
      const link = document.createElement("a");
      link.href = url;
      link.download = name;
      link.click();
      setTimeout(() => URL.revokeObjectURL(url), 30_000);
    }
  } catch (error) {
    await output?.abort().catch(() => {});
    throw error;
  } finally {
    cancellation.abort();
    worker?.terminate();
  }
}
