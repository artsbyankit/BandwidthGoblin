#!/usr/bin/env python3
"""Draws every icon file from assets/icon/icon.svg. Needs `resvg` (cargo install resvg) and, for
the Mac's file, macOS. The dark-mode icon is the same drawing with black and white swapped."""
import pathlib, struct, subprocess, tempfile

root = pathlib.Path(__file__).resolve().parent.parent
icons = root / "assets/icon"
svg = icons / "icon.svg"


def draw(source, size, to):
    subprocess.run(["resvg", "-w", str(size), "-h", str(size), str(source), str(to)], check=True)


with tempfile.TemporaryDirectory() as room:
    room = pathlib.Path(room)
    turned = room / "dark.svg"
    turned.write_text(svg.read_text().replace("#000", "@").replace("#fff", "#000").replace("@", "#fff"))
    draw(svg, 1024, icons / "icon.png")
    draw(svg, 256, root / "crates/bg-desktop/icon.png")
    draw(turned, 256, root / "crates/bg-desktop/icon-dark.png")
    draw(svg, 512, root / "assets/logo.png")
    draw(turned, 512, root / "assets/logo-dark.png")

    sizes = [16, 32, 48, 64, 128, 256]
    pictures = []
    for size in sizes:
        draw(svg, size, room / "one.png")
        pictures.append((room / "one.png").read_bytes())
    at, head = 6 + 16 * len(sizes), struct.pack("<HHH", 0, 1, len(sizes))
    for size, picture in zip(sizes, pictures):
        head += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(picture), at)
        at += len(picture)
    (icons / "icon.ico").write_bytes(head + b"".join(pictures))

    for size in (16, 32, 48, 128):
        draw(svg, size, root / f"extension/icons/{size}.png")

    iconset = room / "icon.iconset"
    iconset.mkdir()
    for size in (16, 32, 128, 256, 512):
        draw(svg, size, iconset / f"icon_{size}x{size}.png")
        draw(svg, size * 2, iconset / f"icon_{size}x{size}@2x.png")
    subprocess.run(["iconutil", "-c", "icns", str(iconset), "-o", str(icons / "icon.icns")], check=True)
