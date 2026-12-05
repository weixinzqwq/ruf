"""Run the active skill tab's original and candidate detail dispatch in both listener orders."""
from argparse import ArgumentParser, Namespace
from pathlib import Path
from observe_skin_motion import INTERFACES, abc_tags
from test_notice_patch import run_probe
from test_pet_tab_switch import isolate_backpack_abc

if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    for key in ("original", "candidate", "work", "runner"):
        parser.add_argument("--" + key, required=True, type=Path)
    args = parser.parse_args()
    interface, = abc_tags(INTERFACES.read_bytes(), lambda name: name == b"mmo/interfaces/IDispose")
    for key, expected in (("original", "panel-first 1,2 2,3,3,4\npage-first 2,2 2,3,4,4\n"),
                          ("candidate", "panel-first 2 2,4\npage-first 2 2,4\n")):
        work = args.work / key
        trial = Namespace(candidate=isolate_backpack_abc(getattr(args, key), work), runner=args.runner, work=work)
        run_probe(trial, "aola_active_skill_tab", "PetActiveTabProbe", "PetActiveTabProbeAccess.java", interface, expected)
