"""Run the patched dialog and its original timeline against an offline bag."""
import argparse
import os
import shutil
import struct
import subprocess
from pathlib import Path

from wx_game_ui import ASC, HERE, JAVA, compile_globals, iter_tags, unpack_swf


def tag(kind, payload):
    return struct.pack("<HI", (kind << 6) | 63, len(payload)) + payload


def run_probe(candidate, runner, work, name, probe, expected):
    fixture = work / "tests/swfs" / name
    fixture.mkdir(parents=True)
    compile_globals(work)
    source = Path(shutil.copyfile(HERE / "harness" / (probe + ".as"), work / (probe + ".as")))
    subprocess.run([JAVA, "-jar", ASC, "-AS3", "-import", work / "playerglobal.abc", source], check=True)
    body = unpack_swf(candidate.read_bytes())
    _, offset, symbols, raw = next(t for t in iter_tags(body) if t[0] == 76)
    root = struct.pack("<H", int.from_bytes(symbols[:2], "little") + 1) + symbols[2:] + b"\0\0" + probe.encode() + b"\0"
    abc = tag(82, bytes(4) + b"probe\0" + source.with_suffix(".abc").read_bytes())
    first = next(pos for kind, pos, _, _ in iter_tags(body) if kind == 82)
    body = body[:first] + abc + body[first:offset] + tag(76, root) + body[offset + len(raw):]
    (fixture / "test.swf").write_bytes(b"FWS\x12" + struct.pack("<I", len(body) + 8) + body)
    (fixture / "test.toml").write_text("num_frames = 3\n", encoding="ascii")
    (fixture / "output.txt").write_text(expected, encoding="utf-8")
    result = subprocess.run([runner, name, "--exact", "--nocapture"], cwd=work,
                            env={**os.environ, "RUFFLE_TEST_OPTS": "--compile-mode use-precompiled"},
                            capture_output=True, timeout=60)
    log = result.stdout + result.stderr
    (work / "runner.log").write_bytes(log)
    if result.returncode or b"1 passed" not in log:
        raise ValueError(f"{name} regression failed. See {work / 'runner.log'}")
    print("PASS", name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("candidate", "runner", "work"):
        parser.add_argument("--" + flag, type=Path, required=True)
    args = parser.parse_args()
    run_probe(args.candidate.resolve(), args.runner.resolve(), args.work.resolve(), "trait_upgrade", "WxTraitProbe",
              "switch true true 能量果优先\nlayout true true true\ngrid true 2 60 62\n"
              "next 4 63 80\nback true\noriginal 480\npage only 5200 true false\nother page false\nfiltered 1 1 1\n"
              "full 100 false false 60\nselected fruit true\nagain 100\ntraits 特性优先 160 跨页选材 · 2张\n"
              "repeat 160\nfallback 4980\nfruit 能量果优先 20\nconfirm overflow 2\n"
              "all 4980\ndisposed 4980\n")
