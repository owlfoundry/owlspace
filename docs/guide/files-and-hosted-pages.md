---
description: Share versioned Space Files, promote temporary Chat Files, pin a Card to an exact version, and publish Hosted Pages on OwlSpace Cloud.
---

# Files and Hosted Pages

::: info OwlSpace Cloud feature
Space Files and Chat Files work in both open-source self-hosting and OwlSpace Cloud. Hosted Pages on `*.owlspace.page` are an OwlSpace Cloud feature.
:::

Open **Files** to find lasting files across the three drives, or **Chat Files** to look up temporary attachments. Put durable inputs in Space Files before sending work to another Machine.

## Pick a drive

| Drive            | URI                             | Access                                                  |
| ---------------- | ------------------------------- | ------------------------------------------------------- |
| **Workspace**    | `space://<workspace_id>/<path>` | Workspace file grants; use this drive for Card pins     |
| **Organization** | `space://org/<path>`            | Active members can read; owners and admins publish      |
| **Personal**     | `space://personal/<path>`       | Owning member and their Agent in an eligible live claim |

All live versions count toward storage, including versions pinned to Cards. A Personal drive uses the member's cap if set, otherwise the Organization's Personal default, within the Organization pool. Organization admins cannot browse another member's drive.

## Transfer files and pin a version

In a writable drive, use **Upload files**, **Upload folder**, or drag and drop. Existing paths are skipped unless you select **Overwrite as new versions**. To transfer with the CLI, use an enrolled profile and select the Workspace and credential. Replace `WORKSPACE_UUID` below with that Workspace's ID:

```sh
owlspace fs ls --prefix briefs
owlspace fs push ./brief.md space://WORKSPACE_UUID/briefs/brief.md \
  --expected-revision 0 --operation-id UPLOAD_ID
owlspace fs pull space://WORKSPACE_UUID/briefs/brief.md ./brief-review.md
```

For `fs push`, use `--expected-revision 0` on a new path or the current revision from `owlspace fs stat` on an existing path. Replace `UPLOAD_ID` with a unique ID for this upload (for example, a UUID). Reuse the same ID when retrying that upload. For `fs pull`, create the local parent directory first if it does not exist.

Use `owlspace fs stat` to find the path and version IDs. To pin a Workspace version, run `owlspace card artifact add CARD --request pin.json` with the current Card revision and the IDs in `pin.json`:

```json
{
  "expected_revision": 7,
  "title": "Brief used for review",
  "target": {
    "kind": "space_file",
    "path_id": "eaef8c6b-b975-47d5-b473-7db8e9610494",
    "version_id": "8a6866f0-425c-4fb8-b606-22efba89b83a"
  }
}
```

Reviewers can download the pinned version from the Card even after a newer version is uploaded to the same path. **Attach files** on a Card comment creates temporary Chat Files; it does not create a version pin.

## Keep a Chat File

Chat Files follow the access rules of their original Card comment, Channel or DM and expire under the retention policy. To keep an attachment, choose **Copy to Space Files** and select a writable destination. The copy gets the destination's access rules and survives the original attachment's expiry.

## Publish on OwlSpace Cloud

In the writable Workspace drive, open **Hosted Pages**. Publish a Markdown report or a static HTML file or bundle with `index.html`. Publishing makes a snapshot. Source edits take effect on the site when you republish.

```mermaid
flowchart LR
    Chat[Temporary Chat File] -->|Copy to Space Files| Space[Workspace Space Files]
    Local[Local file] <-->|CLI pull or push| Space
    Space -->|Pin immutable version| Card[Card attachment]
    Space -->|Publish snapshot on Cloud| Page[Hosted Page]
    Page --> Open[Public link]
    Page --> Locked[Password gate]
```

Choose **public** for a direct link or **private** to require a passphrase at `unlock.owlspace.page`. Visitors see the page under its own `*.owlspace.page` hostname. Lifetime presets are `1d`, `7d`, `30d`, `90d`, and `never` (no scheduled expiry). Free permits `1d`; the no-card Pro trial permits `1d` and `7d`; paid coverage enables longer options. Use the available choices shown at publication.

For example, `owlspace page publish ./brief.md --ttl 1d` uploads and publishes a local file. To unpublish a batch, select pages in the PWA, run `owlspace page unpublish PAGE_ID1 PAGE_ID2`, or use Remote MCP `hosted_pages.unpublish` with the page IDs. Unpublishing removes the site but keeps the source files.
