"""Run the actual retired-movie and loader guards from a candidate petfightnew in offline AVM2."""
from test_wx_battle_effects import run_sites
from test_notice_patch import probe_args


if __name__ == "__main__":
    args = probe_args(__doc__)
    expected = [
        "plain 1 1 true true 1 true",
        "bitmap 1 1 1 true",
        "active 4",
        "disposed 4",
        "missing-domain 4",
        "missing-callback 4",
        "retired-preload 1 true true true true",
    ]
    run_sites(args.candidate.resolve(strict=True), args.runner.resolve(strict=True), args.work.resolve(),
              "retired_pet_cleanup", "PetCleanupProbe", expected)
