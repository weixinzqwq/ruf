"""Exercise shipped GQ burst selection and playback with offline fixtures."""
import argparse
import os
from pathlib import Path
import shutil
import struct
import subprocess

from mypro_battle_effects import HELPER_NAME, HERE, _doabc
from observe_skin_motion import ASC, ENGINE, JAVA, iter_tags, unpack_swf


def run(candidate, runner, work):
    helper, = [p for kind, _, p, _ in iter_tags(unpack_swf(candidate.read_bytes()))
               if kind == 82 and p[4:].startswith(HELPER_NAME)]
    if helper.count(b"flash.external") != 1:
        raise ValueError("Unexpected host namespace in burst selector")
    helper = _doabc(helper.replace(b"flash.external", b"probe.external"))

    label = "mypro_battle_burst"
    fixture = work / "tests/swfs" / label
    fixture.mkdir(parents=True)
    source = Path(shutil.copyfile(HERE / "harness/MyProBurstProbe.as", work / "MyProBurstProbe.as"))
    globals_dir = ENGINE / "core/src/avm2/globals"
    commands = [
        [JAVA, "-classpath", ASC, "macromedia.asc.embedding.ScriptCompiler", "-optimize", "-builtin",
         "-apiversioning", "-outdir", work, "-out", "playerglobal", globals_dir / "Toplevel.as", globals_dir / "globals.as"],
        [JAVA, "-jar", ASC, "-AS3", "-import", work / "playerglobal.abc", "-swf", "MyProBurstProbe,100,100,30", source],
    ]
    with (work / "compile.log").open("wb") as log:
        for command in commands:
            subprocess.run(command, cwd=work, stdout=log, stderr=subprocess.STDOUT, check=True)

    body = unpack_swf(source.with_suffix(".swf").read_bytes())
    first = next(start for kind, start, _, _ in iter_tags(body) if kind in (72, 82))
    body = body[:first] + helper + body[first:]
    (fixture / "test.swf").write_bytes(b"FWS\x12" + struct.pack("<I", len(body) + 8) + body)
    (fixture / "test.toml").write_text("num_frames = 460\n", encoding="ascii")
    (fixture / "output.txt").write_text(
        "no-rule\ndefault-bitmap-plan\nenemy-off\nenemy-on\nmixed-versions\ncatalog-not-ready\n"
        "default-common-plan\nforced-full\nexcluded\ndefault-simple-skin-plan\n"
        "projected-model\nhost-absent\nhost-error\n"
        "bitmap-complete-once\nbitmap-missing-middle-fallback-once\nbitmap-missing-last-fallback-once\n"
        "bitmap-missing-frame-export\nbitmap-mixed-blank-and-visible-frames\nbitmap-all-blank-frames-fall-back\n"
        "partial-target-exports-stay-out-of-original-domain\ncommon-builds-skin-at-anchor\ncommon-missing-skin\n"
        "common-missing-shared\ncommon-missing-skin-export\n"
        "simple-skin-complete\nsimple-missing-export\nsimple-scheduler-throws\n"
        "cancel-exact-callback-and-ignore-late-dispatch\nnormal-callback\n"
        "silent-requests-time-out-and-fall-back\n",
        encoding="ascii")
    result = subprocess.run([runner, label, "--exact"], cwd=work, capture_output=True, timeout=60,
                            env={**os.environ, "RUFFLE_TEST_OPTS": "--compile-mode use-precompiled"})
    output = result.stdout + result.stderr
    (work / "runner.log").write_bytes(output)
    print(output.decode(errors="replace"))
    if result.returncode or b"1 passed" not in output:
        raise SystemExit(1)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("candidate", "runner", "work"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    run(args.candidate.resolve(strict=True), args.runner.resolve(strict=True), args.work.resolve())
