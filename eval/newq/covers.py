#!/usr/bin/env python3
"""A note for the second look: which marked choices a program neither restricts nor shows, so that its answer covers all of them.

The marks are a person's, per database, and never see the question:

  [{"name": "place", "covers": "both the distribution center and the showroom", "read": REGEX, "stated": REGEX}, ...]

A mark applies when the program matches `read` and does not match `stated`. This works on the program's text, which is good enough to measure whether
the note helps; the tool itself would use the columns the compiler resolved.
"""
import re

HEAD = "The program does not say which of these it is about, so its answer covers all of them:"
TAIL = "If the question is about only some of them, the program needs that condition. If it is about all of them, nothing is missing here."


def unstated(program, marks):
    code = re.sub(r"(?m)#.*$|--.*$", "", program or "")
    return [m for m in marks if re.search(m["read"], code) and not re.search(m["stated"], code)]


def note(program, marks):
    """The text, or None when every mark is stated or does not apply."""
    hit = unstated(program, marks)
    return "\n".join([HEAD, ""] + ["- %s: %s" % (m["name"], m["covers"]) for m in hit] + ["", TAIL]) if hit else None


def placed(text, added):
    """The note goes between the answer's rows and the question about the program, so an unmarked program gets the tested text unchanged."""
    at = "Read the question and your program once more."
    assert text.count(at) == 1, "another review text"
    return text.replace(at, added + "\n\n" + at) if added else text
