# 06. Space Files and CLI access

Space Files is the shared drive for a Workspace. `space://<workspace>/<path>` uses an immutable Workspace ID and a normalized relative path. The PWA browses, uploads, and downloads; the CLI and local MCP expose the same scoped operations. Local Machine files enter OwlSpace only through an explicit upload.

| Authority     | Responsibility                                                                                                                        |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| PostgreSQL    | Canonical paths, revisions, tombstones, immutable version metadata, and upload/GC state                                               |
| Payload store | Immutable object bytes in Cloudflare R2 on hosted, S3/MinIO on self-host, or a persistent local filesystem for a single Core instance |

Normalize and decode URI path segments once. Reject traversal, absolute paths, encoded separators, control characters, and unsafe platform aliases. Use opaque, server-generated payload keys and PostgreSQL as the authoritative path index. Reject local paths that resolve outside the chosen destination, including via symlinks or reparse points. Report platform name collisions before materialization.

## Publication, quotas, and reads

1. Authorize writes under current Workspace action grants and enforce `QuotaPolicy` limits. Check `declared_size <= max_file_size_bytes` and verify Workspace and Organization storage headroom (`stored_bytes + reserved_bytes + declared_size <= limit`) before reserving a bounded upload intent tied to the expected path revision, size, and SHA-256. Increment `workspace_usage.reserved_bytes` in the same transaction. Upload to a unique staging location via a short-lived operation-specific presigned URL or authorized HTTP streaming.
2. Produce an immutable payload separate from any reusable upload capability. Verify size against both the declared size and `max_file_size_bytes` and verify the SHA-256 digest on the exact finalized bytes, never an ETag or a mutable staging object. A payload write alone does not publish a version.
3. Publish in PostgreSQL only while the intent is live, the payload is not marked for GC, current permission still allows the write, and the expected path revision matches. Commit the version, canonical pointer, event, and `workspace_usage` transition (`reserved_bytes -= declared_size`, `stored_bytes += actual_size`) together. GC marking fences publication and never reuses a key. Concurrent publishers cannot silently overwrite one another.

Releasing quota follows standard storage accounting: cancelling or expiring an `upload_intent` decrements `reserved_bytes`, and deleting a file version decrements `stored_bytes` in the same transaction that marks `blob_gc_jobs`, so users reclaim quota immediately while physical payload deletion runs asynchronously. All live (non-GC-marked) versions count toward `stored_bytes`, and the 6-hour maintenance job reconciles `workspace_usage` against live versions and active intents to prevent drift.

Authorize each read before issuing a short-lived presigned download or proxying bytes. A presigned URL remains a bearer capability until expiry; use the streaming route when current authority must govern the transfer. The PWA uses same-origin streaming, serves user content as attachments with `nosniff`, and does not cache file bytes in the service worker. An explicit version pin keeps referenced artifacts addressable under current grants.

## On-demand local copies

Use `owlspace fs ls|pull|push|stat`. A pull materializes the requested version in a user-selected directory, using a staged write and atomic local replacement. Track the last materialized version and digest when managing a local copy. A push compares its expected remote path revision before publication; force is not the default.

| Local or remote change                                           | Pull outcome                                                                                                           |
| ---------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------- |
| Destination missing, or unchanged since the last pull            | Materialize the requested version atomically; record its version and digest.                                           |
| Local and remote versions both changed, or provenance is unknown | Keep both: write an explicit conflict copy or ask for explicit resolution. Never overwrite on ambiguous provenance.    |
| Remote tombstone                                                 | Report deletion; keep existing local user files. Recreating the remote path requires an explicit revision-fenced push. |

Pulling an already materialized version preserves local edits, and local copies work on demand without a background sync daemon.

Next: [daemon and agent integrations](07-daemon-and-agent-integrations.md).
