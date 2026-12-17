export async function copyText(
  source: { clipboard?: Pick<Clipboard, "writeText"> },
  text: string,
): Promise<boolean> {
  try {
    const clipboard = source.clipboard;
    if (!clipboard) return false;
    await clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}
