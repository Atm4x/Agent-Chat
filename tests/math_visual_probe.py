"""Run the real isolated MCP native math visual regression, without the retired launch invitation fixture.

Usage: python tests/math_visual_probe.py target/<...>/debug/build/agent-chat/<hash>/out/agent_chat-<hash>.exe
"""
import os, pathlib, re, subprocess, sys
root=pathlib.Path.cwd().resolve()
exe=pathlib.Path(sys.argv[1]).resolve(strict=True)
assert exe.is_relative_to(root / "target") and re.fullmatch(r"agent_chat-[0-9a-f]{16}(?:\.exe)?",exe.name), "Pass a Cargo test executable"
out=root/"target"/"math-visual-verified"; out.mkdir(exist_ok=True)
subprocess.run([exe,"native_wasmi_math_preview_geometry_and_pixels","--nocapture"],check=True,env=dict(os.environ,AGENT_CHAT_MATH_PREVIEW_DIR=str(out)))
print(out)
