import os, sys, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from fresh_test import kind, sign, verdict


def pair(good, bad, spoiled, mended):
    b = {i: "content" if i < bad else "right" for i in range(good + bad)}
    a = dict(b)
    a.update({i: "right" for i in range(mended)})
    a.update({bad + i: "failed" for i in range(spoiled)})
    return b, a


class Rule(unittest.TestCase):
    def test_words(self):
        for args, runs, word in [((30, 9, 0, 3), 1, "helps on new questions"), ((30, 9, 0, 2), 1, "no clear gain"), ((30, 9, 1, 4), 1, "helps on new questions"), ((30, 9, 2, 9), 1, "does harm"),
                                 ((40, 9, 2, 9), 1, "helps on new questions"), ((30, 7, 0, 7), 1, "second run needed"), ((30, 7, 0, 7), 2, "undecided on the gain, no harm"), ((30, 7, 2, 7), 1, "does harm")]:
            self.assertEqual(verdict(*pair(*args), runs), word, args)

    def test_sign(self):
        self.assertEqual(sign(0, 0), 1.0)
        self.assertAlmostEqual(sign(6, 0), 0.03125)

    def test_kind(self):
        q = {"gold_rows": [["a", "1.00"], ["b", "2.00"]], "ordered": True, "money": []}
        rec = lambda rows: {"outcome": "wrong_silent", "turns": [{"status": "ok", "rows": rows, "row_count": len(rows)}]}
        for rows, k in [([["a", "1"], ["b", "2"]], "right"), ([["x", "1"], ["y", "2"]], "label"), ([["a", "1"], ["b", "3"]], "content"), ([["a", "1"]], "content")]:
            self.assertEqual(kind(q, rec(rows)), k, rows)


unittest.main()
