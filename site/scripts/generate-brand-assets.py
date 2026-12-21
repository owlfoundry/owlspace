#!/usr/bin/env python3
"""Render and sync OwlSpace's brand kit from its canonical rounded SVG."""

import argparse
from io import BytesIO
from pathlib import Path
from xml.etree import ElementTree as ET

import gi
from PIL import Image

gi.require_version("Rsvg", "2.0")
from gi.repository import Rsvg

ROOT = Path(__file__).resolve().parents[2]
SITE = ROOT / "site/public"
BRAND = SITE / "brand"
PWA = ROOT / "crates/owlspace-server/web/public"
SVG_NS = "http://www.w3.org/2000/svg"


def render(svg: bytes) -> Image.Image:
    pixbuf = Rsvg.Handle.new_from_data(svg).get_pixbuf()
    return Image.frombytes("RGBA", (pixbuf.get_width(), pixbuf.get_height()), pixbuf.get_pixels())


def encode(image: Image.Image, format: str = "PNG", **options) -> bytes:
    out = BytesIO()
    image.save(out, format=format, **options)
    return out.getvalue()


def resized(image: Image.Image, size: int) -> bytes:
    return encode(image.resize((size, size), Image.Resampling.LANCZOS))


def flatten(image: Image.Image, fill: str) -> Image.Image:
    background = Image.new("RGB", image.size, fill)
    background.paste(image, mask=image.getchannel("A"))
    return background


def outputs() -> dict[Path, bytes]:
    icon = (BRAND / "owlspace-icon.svg").read_bytes()
    root = ET.fromstring(icon)
    tile = root.find(f"{{{SVG_NS}}}rect")
    assert tile is not None
    linen = tile.attrib["fill"]
    rounded = render(icon)
    full_bleed = flatten(rounded, linen)
    root.remove(tile)
    ET.register_namespace("", SVG_NS)

    assets = {
        "owlspace-icon-flat.svg": icon,
        **{f"owlspace-icon-{size}.png": resized(rounded, size) for size in (1024, 512, 192)},
        **{f"owlspace-avatar-{size}.png": resized(full_bleed, size) for size in (1024, 512)},
        "owlspace-apple-touch-180.png": resized(full_bleed, 180),
        "owlspace-oauth-120.png": resized(full_bleed, 120),
        "owlspace-maskable-512.png": resized(full_bleed, 512),
        "favicon.ico": encode(rounded, "ICO", sizes=[(16, 16), (32, 32), (48, 48)]),
    }
    mark_paths = root.findall(f".//{{{SVG_NS}}}path")
    cocoa = mark_paths[0].attrib["fill"]
    for name, ink, accent in (
        ("dark", cocoa, mark_paths[-1].attrib["fill"]),
        ("light", linen, "#E4A98B"),
        ("mono", "currentColor", "currentColor"),
    ):
        for index, path in enumerate(mark_paths):
            path.set("fill", ink if index < 2 else accent)
        mark = ET.tostring(root, encoding="utf-8") + b"\n"
        assets[f"owlspace-mark-{name}.svg"] = mark
        if name != "mono":
            image = render(mark)
            assets[f"owlspace-mark-{name}-512.png"] = resized(image, 512)
            if name == "light":
                assets["owlspace-avatar-dark-512.png"] = resized(flatten(image, cocoa), 512)

    files = {BRAND / name: contents for name, contents in assets.items()}
    files.update({
        SITE / "favicon.svg": icon,
        SITE / "favicon-192.png": assets["owlspace-icon-192.png"],
        SITE / "favicon.ico": assets["favicon.ico"],
        SITE / "apple-touch-icon.png": assets["owlspace-apple-touch-180.png"],
        PWA / "favicon.svg": icon,
        PWA / "apple-touch-icon.png": assets["owlspace-apple-touch-180.png"],
        PWA / "icon-192.png": assets["owlspace-icon-192.png"],
        PWA / "icon-512.png": assets["owlspace-icon-512.png"],
        PWA / "icon-maskable-512.png": assets["owlspace-maskable-512.png"],
    })
    return files


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="report stale outputs without writing")
    args = parser.parse_args()
    stale = []
    for path, data in outputs().items():
        if not args.check:
            path.write_bytes(data)
        elif not path.is_file() or path.read_bytes() != data:
            stale.append(str(path.relative_to(ROOT)))
    if stale:
        parser.exit(1, "Stale brand assets:\n" + "\n".join(stale) + "\n")


if __name__ == "__main__":
    main()
