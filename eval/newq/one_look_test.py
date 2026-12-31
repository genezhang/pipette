#!/usr/bin/env python3
"""ONE_LOOK.md: every shown answer gets its second look; the other attempt gets one only where the first answers differ, and a warning if the two still do. Prints counts only.

  python3 newq/one_look_test.py QUESTIONS CHECKS1 CHECKS2 LOOK1 LOOK2      (as sampled_test.py)"""
import os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sampled_test  # noqa: E402
from sampled_test import agree, ran  # noqa: E402


def steps(first, other, look, look_other):
    """The answer shown for the first attempt, whether it gets a warning, whether the other attempt needed a look too."""
    if ran(first) and ran(other) and agree(first, other):
        return look, False, False
    return look, ran(look) and ran(look_other) and not agree(look, look_other), True


sampled_test.steps = steps

if __name__ == "__main__":
    sampled_test.main()
