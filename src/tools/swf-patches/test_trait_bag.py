"""Exercise the 60-slot timeline, native filters and item menu against an offline bag."""
import argparse
from pathlib import Path

from test_trait_upgrade import run_probe


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("candidate", "runner", "work"):
        parser.add_argument("--" + flag, type=Path, required=True)
    args = parser.parse_args()
    run_probe(args.candidate.resolve(), args.runner.resolve(), args.work.resolve(), "trait_bag", "WxTraitBagProbe",
              "layout true true true true\nfirst 1/2 60\nitem 60 true\nupgrade 60\n"
              "second 2/2 3\nitem 61 true\nupgrade 61\nback 1/2 60\nitem 1 true\nupgrade 1\n"
              "purple 1/1 2\nitem 62 true\nupgrade 62\nempty 0\nfruit 1/1 1\nitem 33 true\nupgrade 33\n"
              "disposed 0\n")
