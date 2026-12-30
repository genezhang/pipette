#!/usr/bin/env python3
"""The reply rules of review_run.py. python3 newq/test_review_run.py"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import review_run as V  # noqa: E402

F = "```pipette\norders | keep id\n```"
for reply, stop, want in [("x\nNO CHANGE", "stop", "no change"), ("**NO CHANGE.**", "stop", "no change"), ("```\nNO CHANGE\n```", "stop", "no change"),
                          (F + "\nNO CHANGE", "stop", "no change"), (F, "stop", "program"), (F, "length", "unfinished"), ("", "stop", "unfinished"),
                          ("all met, NO CHANGE needed", "stop", "unfinished"), ("hm NO CHANGE\n" + F, "stop", "program")]:
    assert V.verdict(reply, stop)[0] == want, (reply, stop)
assert V.verdict("```\na\n```\n" + F, "stop")[1] == "orders | keep id"

for a, b, want in [([["1"]], [], "came back empty"), ([["1"]], [[None]], "came back empty"), ([], [], "same rows"), ([[None]], [[None]], "same rows"),
                   ([["1"]], [["2"]], "other rows"), ([], [["2"]], "other rows"), ([["1"], ["2"]], [["2"], ["1"]], "other rows")]:
    assert V.judge(dict(rows=a), dict(rows=b)) == want, (a, b)
assert V.judge(dict(rows=[["1"]]), dict(rows=[["1"]], readings=dict(verdict="differ"))) == "readings differ"


class Script:
    def __init__(self, *replies):
        self.replies, self.asked = list(replies), []

    def ask(self, text):
        self.asked.append(text)
        return self.replies.pop(0), "stop"


answers = {"bad": dict(status="error", diagnostic="no"), "good": dict(status="ok", rows=[["2"]]), "first": dict(status="ok", rows=[["1"]])}
V.run = lambda q, env: answers[q]
block = lambda q: "```pipette\n%s\n```" % q
for replies, want, calls in [([block("good")], ("good", "other rows"), 1), ([block("bad"), block("good")], ("good", "other rows"), 2),
                             ([block("bad"), block("bad")], ("first", "correction failed"), 2), ([block("bad"), "sorry"], ("first", "correction failed"), 2),
                             ([block("first")], ("first", "same rows"), 1), (["NO CHANGE"], ("first", "no change"), 1)]:
    s = Script(*replies)
    q, res, how = V.review(s, answers["first"], "first", {}, "text")
    assert (q, how) == want and len(s.asked) == calls and res is answers[q], (replies, q, how)

# The question about another number of columns.
one, two = dict(status="ok", rows=[["1"]], columns=["a"]), dict(status="ok", rows=[["1", "x"]], columns=["a", "b"])
answers.update(one=one, two=two, right=dict(status="ok", rows=[["3"]], columns=["a"]), none=dict(status="ok", rows=[], columns=["a"]))
T = "new {{NEW}} first {{FIRST}}"
for replies, want, how, calls in [([block("two")], "two", "sent again", 1), (["NO CHANGE"], "one", "no change", 1), ([block("right")], "right", "another program", 1),
                                  (["hm"], "one", "unfinished", 1), ([block("none")], "one", "came back empty", 1), ([block("bad"), block("right")], "right", "another program", 2),
                                  ([block("bad"), block("two")], "two", "sent again", 2), ([block("bad"), block("bad")], "one", "correction failed", 2), ([block("bad"), "NO CHANGE"], "one", "no change", 2)]:
    s = Script(*replies)
    (q, res), got = V.which(s, ("one", one), ("two", two), {}, T)
    assert (q, got) == (want, "asked: " + how) and res is answers[q] and len(s.asked) == calls, (replies, q, got)
    assert s.asked[0] == "new 2 columns (a, b) first 1 column (a)"
# The note.
import covers, note_test  # noqa: E402
M = [dict(name="place", covers="A and B", read=r"\bmoves\b", stated=r"\bplace\b")]
assert covers.note("moves | group : n = count()", M) == covers.HEAD + "\n\n- place: A and B\n\n" + covers.TAIL
assert covers.note("moves | filter place = 'A'", M) is None and covers.note("orders", M) is None and covers.note(None, M) is None
assert covers.note("moves # by place\n| group : n = count()", M)
base = "It returned 1 row.\n\nRead the question and your program once more. Is it right?"
assert covers.placed(base, None) == base and covers.placed(base, "N").replace("N\n\n", "") == base
S0 = {str(i): "content" if i < 19 else "right" for i in range(77)}
mix = lambda real, spoiled: {str(i): "content" if i < real - spoiled or 19 <= i < 19 + spoiled else "right" for i in range(77)}
for real, spoiled, word in [(11, 0, "passes"), (11, 2, "passes"), (11, 3, "fails"), (12, 0, "helps, not enough"), (15, 2, "helps, not enough"), (16, 0, "fails")]:
    assert note_test.result(S0, mix(real, spoiled)) == (real, spoiled, word), (real, spoiled)
print("ok")
