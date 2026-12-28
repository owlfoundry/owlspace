import { ValidationError } from "../i18n/validation-error.ts";

const encoder = new TextEncoder();
const unsafeSegment = /[\p{Cc}/\\:*?"<>|]/u;
const device = /^(?:CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|(?:COM|LPT)[1-9¹²³])$/i;

export function canonicalFilePath(path: string): string {
  const normalized = path.normalize("NFC");
  if (
    encoder.encode(normalized).length > 1024 ||
    normalized
      .split("/")
      .some(
        (part) =>
          !part ||
          encoder.encode(part).length > 255 ||
          /[. ]$/.test(part) ||
          unsafeSegment.test(part) ||
          device.test((part.split(".")[0] ?? "").trimEnd()),
      )
  )
    throw new ValidationError("validation.filePathUnsafe");
  return normalized;
}

export function uniqueFilePaths(paths: readonly string[]): string[] {
  const entries = new Map<string, { path: string; file: boolean }>();
  return paths.map((raw) => {
    const path = canonicalFilePath(raw);
    const parts = path.split("/");
    let prefix = "";
    for (const [index, part] of parts.entries()) {
      prefix += prefix ? `/${part}` : part;
      const file = index === parts.length - 1;
      const key = prefix.toLowerCase().toUpperCase().normalize("NFC");
      const previous = entries.get(key);
      if (previous && (file || previous.file || previous.path !== prefix))
        throw new ValidationError("validation.filePathConflict");
      entries.set(key, { path: prefix, file });
    }
    return path;
  });
}

export type PickedFile = { file: File; path: string };

export function pickedFiles(files: FileList): PickedFile[] {
  return Array.from(files, (file) => ({
    file,
    path: file.webkitRelativePath || file.name,
  }));
}

export async function droppedFiles(
  transfer: DataTransfer,
  descend?: (_path: string) => boolean,
): Promise<PickedFile[]> {
  // Entries and the FileList are readable only during the drop event; capture them synchronously.
  const files = Array.from(transfer.files);
  const entries = Array.from(transfer.items)
    .filter((item) => item.kind === "file")
    .map((item) => item.webkitGetAsEntry());
  if (!entries.length || entries.every((entry) => !entry))
    return files.map((file) => ({ file, path: file.name }));
  const result: PickedFile[] = [];
  async function walk(entry: FileSystemEntry, prefix: string) {
    const path = prefix + entry.name;
    if (entry.isFile) {
      const file = await new Promise<File>((resolve, reject) =>
        (entry as FileSystemFileEntry).file(resolve, reject),
      );
      result.push({ file, path });
    } else if (entry.isDirectory && (!descend || descend(path))) {
      const reader = (entry as FileSystemDirectoryEntry).createReader();
      for (;;) {
        const children = await new Promise<FileSystemEntry[]>(
          (resolve, reject) => reader.readEntries(resolve, reject),
        );
        if (children.length === 0) break;
        for (const child of children) await walk(child, `${path}/`);
      }
    }
  }
  for (const [index, entry] of entries.entries()) {
    if (entry) await walk(entry, "");
    else {
      const file = files[index];
      if (file) result.push({ file, path: file.name });
    }
  }
  return result;
}
