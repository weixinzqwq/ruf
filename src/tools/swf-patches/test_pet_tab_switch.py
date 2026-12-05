"""Run each source's real tab listener, visibility methods and completion callback in AVM2."""
from argparse import ArgumentParser, Namespace
from pathlib import Path
import struct

from observe_skin_motion import INTERFACES, abc_tags, iter_tags, unpack_swf
from test_notice_patch import run_probe

PAGES = ("PetDetailSkill", "PetDetailAbility", "PetDetailInfo", "PetHolySpace", "PetChangeViewPanel", "BargainPetPanel",
         "AoYiViewPanel", "EntrySystemPanel", "PetItem", "PetLevelInfo", "PetGeniusInfo", "PetCharactorInfo",
         "PetStudyInfo", "PetCard", "PetCard2", "Inscription", "AstralSpirit", "GodCard", "HKPanel", "TotePanel",
         "CrystalKeyPanel", "SimpleViewController", "SimpleBar")


def isolate_backpack_abc(source, work):
    movie = source.read_bytes()
    body = unpack_swf(movie)
    tags = list(iter_tags(body))
    markers = (b"mmo.petpackage.panel.inclusion.petdetailinfo", b"PetDetailBase", b"PetPackagePanel")
    main, = [raw for kind, _, payload, raw in tags if kind == 82 and all(mark in payload for mark in markers)]
    # The movie only supplies classes to the runner's local display fixtures.
    # Keep its frame header and main ABC without loading the packaged helpers.
    isolated = body[:tags[0][1]] + main + b"\0\0"
    work.mkdir(parents=True, exist_ok=True)
    path = work / "backpack-abc.swf"
    path.write_bytes(b"FWS" + movie[3:4] + struct.pack("<I", 8 + len(isolated)) + isolated)
    return path

if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    for flag in ("candidate", "original", "work", "runner"):
        parser.add_argument("--" + flag, required=True, type=Path)
    args = parser.parse_args()
    for mode, source in (("original", args.original), ("candidate", args.candidate)):
        rows = []
        for page in PAGES:
            optimized = mode == "candidate" and not page.startswith("Simple")
            counts = "0 0 0/4 0/5 -1/6 1 4 5 5 6" if optimized else "2 1 0/4 0/5 -1/6 1 6 8 9 9"
            rows.append(f"{page} {counts}\n")
        rows.append(f"pair {3 if mode == 'candidate' else 4} 4 2 6/2 2\ndisposed remaining 0\n")
        work = args.work / mode
        case = Namespace(work=work, runner=args.runner, candidate=isolate_backpack_abc(source, work))
        interface, = abc_tags(INTERFACES.read_bytes(), lambda name: name == b"mmo/interfaces/IDispose")
        run_probe(case, "pet_tab_switch", "PetTabSwitchProbe", "PetTabProbeAccess.java",
                  interface, "".join(rows), frames=121)
