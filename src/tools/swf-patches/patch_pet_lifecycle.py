"""Generate reviewed, version-bound ABC edits for pet UI dependencies."""
import argparse
import os
from pathlib import Path
import shutil
import struct
import subprocess

from display_patch import reviewed_table
from observe_skin_motion import JAVA, ROOT, iter_tags, unpack_swf

SOURCES = {
    "interfaces": ("2026121050380262", 1127595, 3),
    "play": ("2026121050380262", 959513, 2),
    "petwarehouse": ("2026110521924920", 757557, 1),
    "totebag_code": ("2026111247635694", 27129, 1),
}
REFERENCE = ROOT / "resources/swf-reference/pet-lifecycle"
TABLE = ROOT / "src/optimization/engine/frontend-utils/src/backends/navigator/aola_pet_lifecycle_edits.rs"


def build(source, out, emit=False):
    out.mkdir(parents=True, exist_ok=False)
    libs = str(ROOT / "toolchain/ffdec/lib/*")
    subprocess.run([JAVA.with_name("javac.exe"), "-encoding", "UTF-8", "-cp", libs, "-d", out,
                    *(Path(__file__).with_name(name + ".java") for name in
                      ("PetTabSwitchPatch", "PetActiveTabSwitchPatch", "PetLifecyclePatch"))],
                   check=True)
    tables = []
    for name, (version, size, expected) in SOURCES.items():
        ref = (source / f"{name}~{version}.swf").resolve(strict=True)
        data = ref.read_bytes()
        if len(data) != size:
            raise ValueError(f"Unrecognized {ref.name}")
        before = b"FWS" + data[3:8] + unpack_swf(data)
        case = out / name
        case.mkdir()
        subprocess.run([JAVA, "-Xmx640m", "-Djava.awt.headless=true", "-cp",
                        str(out) + os.pathsep + libs, "PetLifecyclePatch", ref, case, name], check=True)
        abcs = [(pos + 8, payload, raw) for kind, pos, payload, raw in iter_tags(before[8:]) if kind == 82]
        edits = sorted((int(p.stem) for p in case.glob("*.after")), reverse=True)
        if len(edits) != expected:
            raise ValueError(f"Unexpected ABC count for {name}")
        after = before
        for index in edits:
            pos, payload, raw = abcs[index]
            begin = payload.index(0, 4) + 1
            if (case / f"{index}.before").read_bytes() != payload[begin:]:
                raise ValueError(f"FFDec did not read ABC {index} losslessly")
            payload = payload[:begin] + (case / f"{index}.after").read_bytes()
            tag = struct.pack("<HI", (82 << 6) | 63, len(payload)) + payload
            after = after[:pos] + tag + after[pos+len(raw):]
        after = after[:4] + struct.pack("<I", len(after)) + after[8:]
        (case / "candidate.swf").write_bytes(after)
        shutil.copyfile(ref, case / "original.swf")
        tables.append(reviewed_table(before, after, Path(__file__).name, version, name=name.upper()))
    recipe = "\n".join(tables)
    if emit:
        TABLE.write_bytes(recipe.encode())
    elif TABLE.read_text(encoding="ascii") != recipe:
        raise ValueError("Pet lifecycle edits differ from the reviewed profiles")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=REFERENCE)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--emit-table", action="store_true")
    args = parser.parse_args()
    build(args.source, args.output_dir.resolve(), args.emit_table)
