type Revision = number | undefined;

export function reviewedRevision(
  draft: Revision,
  rejected: Revision,
  latest: Revision,
  acceptLatest = false,
) {
  // Rejection stays attached to the write's revision. A refetch does not opt in to a new write.
  const revision =
    acceptLatest &&
    latest !== undefined &&
    (draft === undefined || latest > draft)
      ? latest
      : draft;
  return {
    revision,
    conflicted: rejected !== undefined && rejected === revision,
  };
}
