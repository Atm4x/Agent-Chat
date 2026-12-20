"""Verify native inline-math pixels in ordinary Markdown and a JSX Markdown node.

Run: python tests/inline_math_visual_probe.py target/<candidate>/debug/agent-chat.exe
Requires Pillow. The debug commands use a fixed synthetic message and no window or DB.
"""
import io
import pathlib
import subprocess
import sys

from PIL import Image

root = pathlib.Path.cwd().resolve()
exe = pathlib.Path(sys.argv[1]).resolve(strict=True)
if not exe.is_relative_to(root / "target") or exe == root / "target/debug/agent-chat.exe":
    raise ValueError("Provide the staged candidate, not the stock executable")

for mode in ("plain", "jsx"):
    png = subprocess.check_output([exe, f"--inline-math-smoke-{mode}"], timeout=8)
    image = Image.open(io.BytesIO(png)).convert("RGB")
    assert image.size == (500, 86), image.size
    prose = [image.getpixel((x, y))[0] for x in range(1, 84) for y in range(20)]
    math = [image.getpixel((x, y))[0] for x in range(97, 283) for y in range(22)]
    # Sample actual math separately from prose, including the thin marks
    # rather than taking the maximum over the entire line.
    ink = sorted(v for v in math if v >= 75)
    assert len(ink) >= 400, (mode, len(ink))
    assert abs(max(ink) - max(prose)) <= 6, (mode, max(ink), max(prose))
    assert ink[len(ink) // 2] >= 153, (mode, ink[len(ink) // 2])
    (exe.parent.parent / f"inline-{mode}-verified.png").write_bytes(png)
    print(mode, "prose peak", max(prose), "math peak", max(ink),
          "stroke median", ink[len(ink) // 2], "covered pixels", len(ink))
