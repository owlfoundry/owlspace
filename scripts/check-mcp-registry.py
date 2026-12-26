"""Check the project's remote-only MCP Registry manifest without network access."""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# The project uses a small, fixed subset of the 2025-12-11 Registry schema.
# Keep the remote, icon and repository pinned to the official deployment.
FIELDS = {
    "$schema": "https://static.modelcontextprotocol.io/schemas/2025-12-11/server.schema.json",
    "name": "io.github.owlfoundry/owlspace",
    "title": "OwlSpace",
    "version": "0.0.0-dev",
    "repository": {"url": "https://github.com/owlfoundry/owlspace", "source": "github"},
    "websiteUrl": "https://owlspace.app/",
    "icons": [
        {
            "src": "https://owlspace.app/brand/owlspace-icon-512.png",
            "mimeType": "image/png",
            "sizes": ["512x512"],
        }
    ],
    "remotes": [{"type": "streamable-http", "url": "https://owlspace.app/api/mcp"}],
}


def check(manifest):
    if not isinstance(manifest, dict) or manifest.keys() != FIELDS.keys() | {"description"}:
        raise ValueError("expected only the supported remote server fields")
    for key, value in FIELDS.items():
        if manifest[key] != value:
            raise ValueError(f"unexpected {key}: expected {value!r}")
    description = manifest["description"]
    if not isinstance(description, str) or not description.strip() or len(description) > 100:
        raise ValueError("description must be nonblank and at most 100 characters")


if __name__ == "__main__":
    try:
        check(json.loads((ROOT / "server.json").read_text(encoding="utf-8")))
    except (OSError, ValueError) as error:
        raise SystemExit(f"server.json: {error}") from error
