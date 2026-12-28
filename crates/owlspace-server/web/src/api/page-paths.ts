// Capability routes are literal origin-relative paths, without URL normalization.
export function pageApiPath(value: string): string | undefined {
  if (!value.startsWith("/")) return;
  const path = value.endsWith("/") ? value.slice(0, -1) : value;
  const segments = path.slice(1).split("/");
  if (
    segments.some(
      (segment) =>
        !segment ||
        /[^A-Za-z0-9._~-]/.test(segment) ||
        segment === "." ||
        segment === "..",
    )
  )
    return;
  return path;
}

export function pageManagementHref(value?: string | null): string | undefined {
  if (
    !value ||
    value.includes("\\") ||
    Array.from(value).some((character) => character.charCodeAt(0) <= 32)
  )
    return;
  const path = value.split(/[?#]/, 1)[0];
  if (path === "/" || (path && pageApiPath(path))) return value;
}

export function publishedPageHref(value: string): string | undefined {
  try {
    const url = new URL(value);
    if (
      ["https:", "http:"].includes(url.protocol) &&
      !url.username &&
      !url.password
    ) {
      return url.href;
    }
  } catch {
    // A malformed published URL is not a navigable link.
  }
}

export function workspacePageSource(workspace: string, path: string): string {
  return `space://${workspace}/${path.split("/").map(encodeURIComponent).join("/")}`;
}

export function fileFolders(paths: readonly string[]): string[] {
  const folders = new Set<string>();
  for (const path of paths) {
    for (let i = path.indexOf("/"); i !== -1; i = path.indexOf("/", i + 1)) {
      folders.add(path.slice(0, i));
    }
  }
  return [...folders];
}

export function publishableFolders(paths: readonly string[]): string[] {
  return paths
    .filter((path) => path.endsWith("/index.html"))
    .map((path) => path.slice(0, -"/index.html".length));
}
