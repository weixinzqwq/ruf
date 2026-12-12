"""Exercise cancellation and hidden UI lifecycle guards in headless AVM2 without a login."""
import argparse
import os
from pathlib import Path
import shutil
import struct
import subprocess

from observe_skin_motion import ASC, ENGINE, JAVA, ROOT, abc_tags, iter_tags, unpack_swf
from wx_lineup_backpack import abc_tag

EXPECTED = """main f0,f1,f2,f3
single f0
bitmap true false false
icon true false true
handler true false
tips true false 0
rebound true
warehouse stale 0
warehouse current 1
hk hidden false 0
hk visible true 1
hk cards true 2
detect hidden 0
detect visible 1
detect reopened 2
tote release 1 1 1 true true true
tote stale 1
"""


def run_movies(work, dependencies, backpack, runner):
    fixture = work / "tests/swfs/pet_lifecycle"
    fixture.mkdir(parents=True)
    here = Path(__file__).resolve().parent
    libs = str(ROOT / "toolchain/ffdec/lib/*")
    src = Path(shutil.copyfile(here / "harness/PetLifecycleProbe.as", work / "PetLifecycleProbe.as"))
    globals_dir = ENGINE / "core/src/avm2/globals"
    subprocess.run([JAVA.with_name("javac.exe"), "-cp", libs, "-d", work, here / "PetTabSwitchPatch.java",
                    here / "harness/PetLifecycleProbeAccess.java"], check=True)
    subprocess.run([JAVA, "-Xmx640m", "-Djava.awt.headless=true", "-cp", str(work) + os.pathsep + libs,
                    "PetLifecycleProbeAccess", work,
                    *(dependencies / case / "candidate.swf" for case in ("interfaces", "play", "petwarehouse")),
                    backpack, dependencies / "totebag_code/candidate.swf"], check=True)
    tags = sorted(work.glob("*-*.abc"))
    if len(tags) != 9:
        raise ValueError(f"Expected 9 selected ABCs, got {tags}")
    subprocess.run([JAVA, "-classpath", ASC, "macromedia.asc.embedding.ScriptCompiler", "-optimize", "-builtin",
                    "-apiversioning", "-outdir", work, "-out", "playerglobal",
                    globals_dir / "Toplevel.as", globals_dir / "globals.as"], check=True)
    subprocess.run([JAVA, "-jar", ASC, "-AS3", "-import", work / "playerglobal.abc", "-swf",
                    "PetLifecycleProbe,100,100,30", src], check=True)
    body = unpack_swf(src.with_suffix(".swf").read_bytes())
    pos = next(pos for kind, pos, _, _ in iter_tags(body) if kind in (72, 82))
    game, = abc_tags((dependencies / "interfaces/candidate.swf").read_bytes(), lambda name: name == b"mmo/interfaces/IDispose")
    # The base class must be defined before the isolated ToteBag subclass is linked.
    stub = Path(shutil.copyfile(here / "harness/ToteOperableView.as", work / "ToteOperableView.as"))
    subprocess.run([JAVA, "-jar", ASC, "-AS3", "-import", work / "playerglobal.abc", stub], check=True)
    game += abc_tag(b"\x01\0\0\0ToteOperableView\0" + stub.with_suffix(".abc").read_bytes())
    game += b"".join(abc_tag(b"\x01\0\0\0" + p.stem.encode() + b"\0" + p.read_bytes()) for p in tags)
    body = body[:pos] + game + body[pos:]
    (fixture / "test.swf").write_bytes(b"FWS\x12" + struct.pack("<I", len(body)+8) + body)
    (fixture / "test.toml").write_text("num_frames = 2\n", encoding="ascii")
    (fixture / "output.txt").write_text(EXPECTED, encoding="ascii")
    result = subprocess.run([runner, "pet_lifecycle", "--exact"], cwd=work,
                            env={**os.environ, "RUFFLE_TEST_OPTS": "--compile-mode use-precompiled"},
                            capture_output=True, timeout=90)
    output = result.stdout + result.stderr
    (work / "runner.log").write_bytes(output)
    print(output.decode(errors="replace"))
    if result.returncode or b"1 passed" not in output:
        raise SystemExit(1)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("work", "dependencies", "backpack", "runner"):
        parser.add_argument("--" + key, type=Path, required=True)
    args = parser.parse_args()
    run_movies(args.work.resolve(), args.dependencies.resolve(), args.backpack.resolve(), args.runner.resolve())
