"""python3 dialog/test_run.py: what a model is shown in a dialog, and the repair loop. No model and no database."""
import os, sys, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import run  # noqa: E402

S = [{"say": "a?"}, {"say": "b?"}, {"say": "c?"}]


class Fake:
    def __init__(self, replies):
        self.replies, self.seen = list(replies), []

    def complete(self, system, messages, meta):
        self.seen.append([dict(m) for m in messages])
        return {"text": "```sql\n%s\n```" % self.replies.pop(0)}


class History(unittest.TestCase):
    def test_first_step_has_no_history(self):
        self.assertEqual(run.history(S[:1], [], "sql"), [{"role": "user", "content": "Question: a?"}])

    def test_answers_come_before_the_next_question(self):
        m = run.history(S, [("select 1", ["x"], [["1"], [None]]), ("select 2", None, None)], "sql")
        self.assertEqual([x["role"] for x in m], ["user", "assistant", "user", "assistant", "user"])
        self.assertEqual(m[1]["content"], "```sql\nselect 1\n```")
        self.assertEqual(m[2]["content"], "It returned 2 rows. The rows:\n\nx\n1\nNULL\n\nQuestion: b?")
        self.assertEqual(m[4]["content"], "It could not be run, so there was no answer.\n\nQuestion: c?")

    def test_only_the_first_rows(self):
        t = run.table(["n"], [[str(i)] for i in range(20)])
        self.assertTrue(t.startswith("It returned 20 rows. The first 8:") and t.endswith("\n7"))
        self.assertEqual(run.table(["n"], []), "It returned 0 rows.")


class Ask(unittest.TestCase):
    up = True

    def go(self, replies, results, repairs=3):
        b, results = Fake(replies), list(results)
        run.R.run_executor = lambda *a, **k: results.pop(0)
        run.alive = lambda env: self.up
        return b, run.ask("s", [{"role": "user", "content": "Question: a?"}], b, {}, {"id": "x"}, repairs)

    def test_repair_then_answer(self):
        b, r = self.go(["bad", "good"], [dict(status="error", diagnostic="no column"), dict(status="ok", rows=[["1"]], columns=["x"])])
        self.assertEqual((r["outcome"], r["query"], len(r["turns"])), ("answered", "good", 2))
        self.assertIn("no column", b.seen[1][-1]["content"])

    def test_empty_answer_goes_back_once(self):
        e = dict(status="ok", rows=[], columns=["x"])
        _, r = self.go(["q1", "q2"], [e, e])
        self.assertEqual((r["outcome"], r["rows"], len(r["turns"])), ("answered", [], 2))

    def test_no_database_is_not_the_models_mistake(self):
        self.up = False
        with self.assertRaises(RuntimeError):
            self.go(["q"], [dict(status="error", diagnostic="connect")])

    def test_gives_up(self):
        _, r = self.go(["q"] * 4, [dict(status="error", diagnostic="d")] * 4)
        self.assertEqual((r["outcome"], r["rows"], len(r["turns"])), ("failed", None, 4))


if __name__ == "__main__":
    unittest.main()
