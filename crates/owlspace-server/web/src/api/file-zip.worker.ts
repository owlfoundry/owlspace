import { sha256 } from "@noble/hashes/sha2.js";
import { bytesToHex } from "@noble/hashes/utils.js";
import { Zip, ZipPassThrough } from "fflate";
import type { ZipInput, ZipMessage, ZipReply } from "./file-zip";

function reply(message: ZipReply, buffers?: Transferable[]) {
  (
    self as unknown as {
      postMessage: (_message: ZipReply, _options?: Transferable[]) => void;
    }
  ).postMessage(message, buffers);
}

function exchange<T extends ZipMessage["kind"]>(kind: T) {
  return new Promise<Extract<ZipMessage, { kind: T }>>((resolve) => {
    self.onmessage = ({ data }: MessageEvent<ZipMessage>) => {
      if (data.kind === kind) resolve(data as Extract<ZipMessage, { kind: T }>);
    };
  });
}

async function openFile(url: string) {
  let response: Response;
  try {
    response = await fetch(url, {
      credentials: "omit",
      mode: "cors",
      redirect: "error",
      cache: "no-store",
      referrerPolicy: "no-referrer",
    });
  } catch {
    throw new Error(
      new URL(url).origin === self.location.origin ? "stream" : "cors",
    );
  }
  if (!response.ok || !response.body) throw new Error("stream");
  return response.body.getReader();
}

async function archive(files: ZipInput[]) {
  let queued: Uint8Array[] = [];
  const zip = new Zip((error, chunk) => {
    if (error) throw error;
    queued.push(chunk);
  });
  const flush = async () => {
    const chunks = queued.map((bytes) => bytes.slice().buffer);
    queued = [];
    if (!chunks.length) return;
    const ack = exchange("written");
    reply({ kind: "chunks", chunks }, chunks);
    await ack;
  };
  let completed = 0;
  let bytes = 0;
  let lastProgress = 0;
  for (let from = 0; from < files.length;) {
    const small = 16 * 1024 * 1024;
    let end = from + 1;
    if (files[from]!.bytes <= small) {
      while (end < files.length && end < from + 3 && files[end]!.bytes <= small)
        end++;
    }
    const tickets = exchange("urls");
    reply({ kind: "tickets", from, end });
    const { urls } = await tickets;
    const readers = await Promise.all(urls.map(openFile));
    for (const [index, reader] of readers.entries()) {
      const file = files[from + index]!;
      const entry = new ZipPassThrough(file.name);
      zip.add(entry);
      const hash = sha256.create();
      let length = 0;
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        length += value.byteLength;
        if (length > file.bytes) throw new Error("integrity");
        hash.update(value);
        entry.push(value);
        await flush();
        bytes += value.byteLength;
        const now = performance.now();
        if (now - lastProgress >= 120) {
          reply({ kind: "progress", completed, bytes });
          lastProgress = now;
        }
      }
      if (length !== file.bytes || bytesToHex(hash.digest()) !== file.sha256)
        throw new Error("integrity");
      entry.push(new Uint8Array(), true);
      await flush();
      completed++;
      reader.releaseLock();
    }
    from = end;
  }
  zip.end();
  await flush();
  reply({ kind: "progress", completed, bytes });
  reply({ kind: "complete" });
}

self.onmessage = ({ data }: MessageEvent<ZipMessage>) => {
  if (data.kind === "start")
    void archive(data.files).catch((error: unknown) => {
      const reason =
        error instanceof Error &&
        (error.message === "cors" || error.message === "integrity")
          ? error.message
          : "stream";
      reply({ kind: "error", reason });
    });
};
