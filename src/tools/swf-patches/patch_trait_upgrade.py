"""Inject the cross-page trait picker into the official upgrade dialog."""
import argparse
import os
import struct
import subprocess
from pathlib import Path

from display_patch import make_candidate
from wx_game_ui import HERE, JAVA, ROOT, compile_globals, compile_script, iter_tags


def build(source, work):
    work.mkdir(parents=True)
    lib = str(ROOT / "toolchain/ffdec/lib/*")
    subprocess.run([JAVA.with_name("javac.exe"), "-encoding", "UTF-8", "-cp", lib, "-d", work,
                    HERE / "PetTabSwitchPatch.java", HERE / "WxTraitPatch.java"], check=True)
    command = [JAVA, "-cp", os.pathsep.join((str(work), lib)), "WxTraitPatch"]
    _, patched = make_candidate(source, work, None, source.stat().st_size, java_command=command)
    compile_globals(work)
    helper = compile_script(work, "WxTraitMaterials")
    tag = struct.pack("<HI", (82 << 6) | 63, len(helper)) + helper
    body = patched[8:]
    panel = (work / "panel.bin").read_bytes()
    (pos, raw), = [(pos, raw) for kind, pos, data, raw in iter_tags(body)
                   if kind == 39 and data[:2] == panel[:2]]
    body = body[:pos] + struct.pack("<HI", (39 << 6) | 63, len(panel)) + panel + body[pos + len(raw):]
    offset, = [pos for kind, pos, _, _ in iter_tags(body) if kind == 82]
    out = patched[:4] + struct.pack("<I", 8 + len(body) + len(tag)) + body[:offset] + tag + body[offset:]
    (work / "trait-upgrade.fws.swf").write_bytes(out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--weekly-source", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    args = parser.parse_args()
    build(args.weekly_source.resolve(strict=True), args.output_dir.resolve())
