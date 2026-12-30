#!/usr/bin/env python3
"""FACTS.md: for how many saved answers each drafted rule would be shown, and how many of those are real errors. Counts only; needs no model.

  python3 newq/facts_reach.py QUESTIONS ANSWERS...     ANSWERS are both.jsonl files of the second look; a later file replaces answers of an earlier one only with --over
"""
import collections, json, os, re, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from fresh_test import REAL, kind  # noqa: E402

W = lambda t, *w: any(re.search(r"\b%s\b" % x, t) for x in w)
MOVES = ("stock_move", "stock_move_line", "stock_picking")
RULES = collections.OrderedDict([
    ("1 till sales are in the moves", lambda t: W(t, "pos_order_line", "pos_order") and W(t, *MOVES)),
    ("2 transit", lambda t: W(t, *MOVES) and W(t, "internal") and not W(t, "transit", "customer", "supplier")),
    ("3 contact persons", lambda t: W(t, "sale_order", "stock_picking", "account_move") and W(t, "res_partner") and not W(t, "commercial_partner_id")),
    ("4 still to ship", lambda t: W(t, "qty_delivered")),
    ("5 reserved", lambda t: W(t, "reserved_quantity")),
    ("6 signs", lambda t: W(t, "in_invoice", "in_refund", "out_refund", "outbound") and W(t, r"amount_\w*signed")),
    ("7 cost lines", lambda t: W(t, "cogs") or (W(t, "expense_direct_cost") and W(t, "product_id", "product_product"))),
    ("8 exchange differences", lambda t: W(t, "account_partial_reconcile") and W(t, "max_date", "date")),
    ("9 suppliers of goods", lambda t: W(t, "in_invoice", "supplier", "supplier_rank") and W(t, "account_move", "account_payment", "res_partner")
     and not W(t, "purchase_order", "purchase_line_id")),
])


def main():
    over, args = "--over" in sys.argv, [a for a in sys.argv[1:] if a != "--over"]
    rows = lambda p: {r["id"]: r for r in map(json.loads, open(p))}
    Q = {i: dict(q, money=q.get("money") or []) for i, q in rows(args[0]).items() if q["dbname"] == "pilot_odoo"}
    files = [rows(p) for p in args[1:]]
    if over:
        files = [{k: v for f in files for k, v in f.items()}]
    shown, wrong, tot = collections.Counter(), collections.Counter(), collections.Counter()
    for f in files:
        for i, q in Q.items():
            if i not in f:
                continue
            t = (f[i]["turns"][-1].get("query") or "").lower()
            bad, hit = kind(q, f[i]) in REAL, [n for n, r in RULES.items() if r(t)]
            tot["answers"] += 1; tot["real errors"] += bad; tot["with a rule"] += bool(hit); tot["with a rule, real errors"] += bool(hit) and bad
            for n in hit:
                shown[n] += 1; wrong[n] += bad
    print(dict(tot))
    for n in RULES:
        print("  %-32s %3d shown, %2d real errors" % (n, shown[n], wrong[n]))


main()
