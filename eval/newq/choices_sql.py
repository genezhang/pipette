#!/usr/bin/env python3
"""A note for the second look at an SQL query: which marked choices it neither restricts nor shows, so that its answer covers all of them.

The marks are the `choices` proposed for the catalog (docs/design/coverage_step.md), and the rules are the same, on the columns the query uses:

  reads, and_reads   the choice applies when the query reads a table of each list
  stated_by          using such a column states the choice, as a condition or as something shown. The keys of a join state nothing: an equality
                     between two columns, USING, or `x IN (SELECT y ...)`. Nor does a column that a CTE or subquery merely passes on; what is done with it counts.
  narrowed_by        such a column counts only when it is compared with a value: the column itself, also renamed, cast or inside lower() or ->>

Needs sqlglot (PYTHONPATH). A query that cannot be parsed gets no note, and `unstated` raises so that the caller can count it.
"""
import json, sys

from sqlglot import exp, parse_one
from sqlglot.optimizer.qualify import qualify
from sqlglot.optimizer.scope import Scope, traverse_scope

HEAD = "The query does not say which of these it is about, so its answer covers all of them:"
TAIL = "If the question is about only some of them, the query needs that condition. If it is about all of them, nothing is missing here."
THIN = (exp.Alias, exp.Paren, exp.Lower, exp.Upper, exp.Trim, exp.Cast, exp.TryCast, exp.JSONExtract, exp.JSONExtractScalar, exp.Coalesce)
COMPARE = (exp.EQ, exp.NEQ, exp.In, exp.Like, exp.ILike, exp.RegexpLike, exp.RegexpILike, exp.SimilarTo, exp.Is)


def bare(e):
    while isinstance(e, (exp.Alias, exp.Paren)):
        e = e.this
    return e if isinstance(e, exp.Column) else None


def thin(e):
    """The column under a rename, a cast, lower() or ->>, or None."""
    while isinstance(e, THIN):
        e = e.this
    return e if isinstance(e, exp.Column) else None


def bases(col, scope, under, seen=()):
    """The table columns `col` is, following it through CTEs and subqueries that pass it on (`under`: what counts as passing on)."""
    src = next((s.sources[col.table] for s in chain(scope) if col.table in s.sources), None)
    if isinstance(src, exp.Table):
        return {(src.name, col.name)}
    out = set()
    if isinstance(src, Scope) and id(src) not in seen:
        for s, sel in branches(src):
            names = src.expression.named_selects
            if col.name in names and names.index(col.name) < len(sel.expressions):
                inner = under(sel.expressions[names.index(col.name)])
                if inner is not None:
                    out |= bases(inner, s, under, seen + (id(src),))
    return out


def chain(scope):
    while scope is not None:
        yield scope
        scope = scope.parent


def branches(scope):
    if scope.set_operation_scopes:
        return [x for u in scope.set_operation_scopes for x in branches(u)]
    return [(scope, scope.expression)] if isinstance(scope.expression, exp.Select) else []


def is_key(col):
    """A key of a join: one side of an equality between two columns, or of `x IN (SELECT y ...)`."""
    p = col.parent
    if isinstance(p, exp.EQ) and bare(p.this) is not None and bare(p.expression) is not None:
        return True
    if isinstance(p, exp.In) and p.args.get("query") is not None and p.this is col:
        return True
    return False


def passed_on(col, scope):
    """A column of a CTE or subquery's list, with nothing done to it. The final list is what the query shows."""
    top = col.parent if isinstance(col.parent, exp.Alias) else col
    return not scope.is_root and isinstance(top.parent, exp.Select) and top.arg_key == "expressions" and not in_root_union(scope)


def in_root_union(scope):
    while scope.parent is not None and scope in (scope.parent.set_operation_scopes):
        scope = scope.parent
    return scope.is_root


def used(sql, schema):
    """(tables read, columns used, columns compared with a value)"""
    tree = qualify(parse_one(sql, read="postgres"), schema=schema, dialect="postgres", validate_qualify_columns=False, quote_identifiers=False, identify=False)
    read, use, cmp_ = set(), set(), set()
    for s in traverse_scope(tree):
        read |= {t.name for t in s.sources.values() if isinstance(t, exp.Table)}
        for c in s.columns:
            if not is_key(c) and not passed_on(c, s):
                use |= bases(c, s, bare)
            e = c
            while isinstance(e.parent, THIN) and e.parent.this is e:
                e = e.parent
            p = e.parent
            if isinstance(p, COMPARE):
                other = p.expression if p.this is e else p.this
                values = p.args.get("expressions") if isinstance(p, exp.In) else [other]
                if values and not (isinstance(p, exp.Is) or any(isinstance(v, exp.Null) or v.find(exp.Column) for v in values if v is not None)):
                    cmp_ |= bases(c, s, thin)
    return read, use, cmp_


def unstated(sql, marks, schema):
    read, use, cmp_ = used(sql, schema)
    named = lambda cols, have: any((t, c) in have or (c == "*" and any(h[0] == t for h in have)) for t, c in (x.split(".") for x in cols))
    return [m for m in marks if read & set(m["reads"]) and ("and_reads" not in m or read & set(m["and_reads"]))
            and not named(m["stated_by"], use) and not named(m.get("narrowed_by", []), cmp_)]


def note(hit):
    return "\n".join([HEAD, ""] + ["- %s: %s" % (m["name"], m["covers"]) for m in hit] + ["", TAIL]) if hit else None


if __name__ == "__main__":      # choices_sql.py MARKS SCHEMA < query
    print(note(unstated(sys.stdin.read(), json.load(open(sys.argv[1])), json.load(open(sys.argv[2])))))
