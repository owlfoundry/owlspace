import { sha256 } from "@noble/hashes/sha2.js";
import { bytesToHex } from "@noble/hashes/utils.js";

const chunkSize = 4 * 1024 * 1024;
self.onmessage = async ({ data: file }: MessageEvent<File>) => {
  try {
    const hash = sha256.create();
    let lastProgress = 0;
    for (let offset = 0; offset < file.size; offset += chunkSize) {
      const end = Math.min(offset + chunkSize, file.size);
      hash.update(new Uint8Array(await file.slice(offset, end).arrayBuffer()));
      const now = performance.now();
      if (now - lastProgress >= 120) {
        self.postMessage({ bytes: end });
        lastProgress = now;
      }
    }
    self.postMessage({ sha256: bytesToHex(hash.digest()) });
  } catch {
    self.postMessage({ error: true });
  }
};
