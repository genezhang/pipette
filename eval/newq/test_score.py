"""python3 test_score.py: the comparison's rules on small rows."""
from score import same_rows as S

yes = [([["a", "0"]], [["A", None]], ()), ([["a", "10.01"]], [["a", "10.00"]], (2,)), ([["a", "10.01"]], [["a", "10.0049"]], (2,)), ([["2013-06", "5"]], [["2013-06-01", "5.0"]], ()),
       ([["x", "1.5"], ["y", "2.5"]], [["2.5", "y"], ["1.5", "x"]], ()), ([[None, "1"]], [["", "1"]], ()), ([["12.3"]], [["12.34"]], ())]
no = [([["a", "0.32"]], [["a", "0.33"]], ()), ([["a", "10.02"]], [["a", "10.00"]], (2,)), ([["Goods / Hydration", "1"]], [["Hydration", "1"]], ()), ([["a", "1"]], [["a", None]], ()),
      ([["a", "1"]], [["a", "1"], ["b", "0"]], ()), ([["x", "0"]], [[None, "0"]], ())]
for g, r, m in yes:
    assert S(g, r, False, m), (g, r)
for g, r, m in no:
    assert not S(g, r, False, m), (g, r)
assert not S([["a", "1"], ["b", "2"]], [["b", "2"], ["a", "1"]], True) and S([["a", "1"], ["b", "2"]], [["b", "2"], ["a", "1"]], False)
assert not S([["a", "0"]], [["a", None]], False, (), loose=False) and not S([["a", "10.01"]], [["a", "10.00"]], False, (2,), loose=False)
print("ok")
