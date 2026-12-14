type SeenNotice = { id: string };

export const isAccessLossStatus = (status: number) =>
  status === 403 || status === 404;

export function visibleNotices<T extends SeenNotice>(
  keys: readonly string[],
  registered: ReadonlyMap<string, readonly T[]>,
): T[] {
  const ids = new Set<string>();
  return keys.flatMap((key) =>
    (registered.get(key) ?? []).filter(({ id }) => {
      if (ids.has(id)) return false;
      ids.add(id);
      return true;
    }),
  );
}

export const noticeIds = (notices: readonly SeenNotice[]): string[] => [
  ...new Set(notices.map(({ id }) => id)),
];
