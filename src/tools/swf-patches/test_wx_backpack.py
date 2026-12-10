"""Exercise the packaged backpack revision, visual skin and HD scaling with an offline host."""
import struct
import sys
import uuid
from pathlib import Path

from observe_skin_motion import INTERFACES, abc_tags, iter_tags, unpack_swf
from patch_wx_backpack import HELPER_TAG_NAME
from test_notice_patch import probe_args, run_probe
from sync_weekly import PATCH_MARKERS, same_candidate


if __name__ == "__main__":
    if len(sys.argv) == 1:
        build = Path(__file__).resolve().parents[3] / "build"
        runners = [p for profile in ("release", "ci") for p in
                   sorted((build / "optimization-target" / profile / "deps").glob("tests-*.exe"),
                          key=lambda f: f.stat().st_mtime, reverse=True)]
        if not runners:
            sys.exit("Supply --runner with a built AVM2 regression executable")
        sys.argv.extend(["--candidate", str(build / "step2-backpack-check/swf-backpack/supplied-wx.swf"),
                         "--runner", str(runners[0]), "--work", str(build / ("step2-probe-" + uuid.uuid4().hex[:8]))])
    args = probe_args(__doc__)
    body = unpack_swf(args.candidate.read_bytes())
    abcs = [tag for tag in iter_tags(body) if tag[0] == 82]
    helper, = [tag for tag in abcs if tag[2][4:].startswith(HELPER_TAG_NAME)]
    for tag in reversed(abcs):
        if tag != helper:
            body = body[:tag[1]] + body[tag[1] + len(tag[3]):]
    args.work = args.work.resolve()
    args.work.mkdir(parents=True)
    # A previous installation of the same official version must be rebuilt.
    candidate = args.candidate.read_bytes()
    marker = b"aolaWxHasBackpackMorph"
    assert marker in PATCH_MARKERS["backpack"] and all(m in candidate for m in PATCH_MARKERS["backpack"])
    stale = args.work / "previous-hooks.swf"
    stale.write_bytes(candidate.replace(marker, b"_" * len(marker)))
    # An obsolete hook must return before reading the manifest digest.
    assert not same_candidate(args.work, {"resource":"backpack","candidateFile":stale.name})
    args.candidate = args.work / "helper.swf"
    args.candidate.write_bytes(b"FWS\x12" + struct.pack("<I", len(body) + 8) + body)
    scale_classes = {b"mmo/interfaces/pet/peticon/PetIconType", b"mmo/interfaces/pet/peticon/PetIconConfig"}
    native_scale = b"".join(abc_tags(INTERFACES.read_bytes(), scale_classes.__contains__))
    run_probe(args, "aola_backpack_revision", "WxBackpackProbe", "WxBackpackHost.java", native_scale,
              "initial false true\nrule changed true true\nsame rule false true\nrestore true true\n"
              "missing result false true\nmissing host false true\nhost resumed true true\n"
              "visual poster priority 5997 5336,533601,0\n"
              "visual invalid explicit poster 533601\n"
              "visual backpack skin 6044 5336,533601,0;5336,533601,6044\n"
              "visual missing skin record 533601 5336,533601,0\n"
              "visual confirmation changed 533601\nvisual rule restored 533601\nvisual absent host 533601 0\n"
              "poster buttons aoqi:7600@static true true 2\nposter open true false true __aola_wx_poster__7__11\n"
              "poster pixels disposed true\nposter closed 1 true 0 true true\nposter reopened true 1 close,open\nposter hides model true false 0 true\nposter unmapped false false 0\n"
              "strip external bg true 0 true 0 true false false true 0 true true true 0 false\n"
              "keep official skin bg false 6044\nstrip official plain bg true 0\n"
              "keep explicit poster bg false 5997\nkeep unmapped bg false 5512\n"
              "visual refresh callback registered true\nvisual refresh updates active view 1 true\n"
              "visual refresh updates controls and icons 3 1 1 1 1 0\n"
              "visual refresh drops closed view 1 3 1 1 1 1 0\n"
              "visual background guards stale loads current,replacement\n"
              "visual normal voice handled locally true 6044,6044,6044\n"
              "visual mapped unlock stays local true 5997,5997\nvisual official unlock retained false 533601\n"
              "retired clips stop recursively 1 1 0 2\nslot effects remain by default add 3\n"
              "slot effects refresh callback registered true\n"
              "slot effects limited to decoration normal 1 true add 1 2\nslot effects restored add 3 true true\n"
              "native scale groups true\n"
              "normal to .3 true true true true\nfresh attachment true true true true\n"
              ".3 to normal true true true true\n.3 to .4 true true true true\n"
              ".4 to .3 true true true true\nsame scale group true true true true\n"
              "no mapping true true true true\nbitmap ignores mapping true true true true\n"
              "unexpected hierarchy true true true true\nmissing host keeps scale true true true true\n")
