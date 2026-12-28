#!/usr/bin/env python3
"""Expected totals, computed in Python from the generators' ledgers. No SQL, no database.

    python3 oracle.py odoo LEDGER [name ...]        # print the named totals (default: all) as JSON
    python3 oracle.py subs LEDGER [name ...]

Each total is a function of the parsed ledger that returns {key: number}. `check.py` compares them with SQL
written separately. Dates are the business's: Pacific time for the Odoo company, New York for the other.
"""
import datetime as dt
import json
import sys
from collections import defaultdict
from decimal import Decimal

from ledger import D, money, read

ODOO, SUBS = {}, {}
FY = ("2025-05-01", "2026-04-30")


def total(reg):
    def deco(f):
        reg[f.__name__] = f
        return f
    return deco


def summed(pairs):
    out = defaultdict(Decimal)
    for k, v in pairs:
        out[k] += D(v)
    return {k: v for k, v in out.items() if v != 0}


def day(s):
    return s[:10]


def month(s):
    return s[:7]


class Books:
    """The Odoo ledger, indexed."""

    def __init__(self, path):
        self.by = defaultdict(list)
        for e in read(path):
            self.by[e["ev"]].append(e)
        void = {e["key"] for e in self.by["entry_void"]}
        self.gl = [(e["date"], a, D(v), e["kind"]) for e in self.by["entry"] if e["key"] not in void for a, v in e["lines"]]
        self.cat = {}
        last = {}
        for e in self.by["order_state"]:
            last[e["order"]] = e
        self.orders = []
        for q in self.by["quotation"]:
            st = last.get(q["order"])
            self.orders.append({**q, "status": st["state"] if st else "draft", "confirmed": st["at"] if st and st["state"] == "sale" else None})
        cancelled = {e["id"] for e in self.by["invoice_state"] if e["state"] == "cancel"}
        self.invoices = [e for e in self.by["invoice"] if e["id"] not in cancelled]
        self.settled = defaultdict(list)
        for e in self.by["settled"]:
            self.settled[e["document"]].append(e)
        self.moves = [(day(e["at"]) if "at" in e else "2025-03-31", e["reason"], m) for e in self.by["stock"] for m in e["moves"]]

    def open_on(self, docs, d):
        for i in docs:
            if i["date"] <= d:
                yield i, D(i["total"] if "total" in i else i["net"]) - sum(D(s["amount"]) for s in self.settled[i["id"]] if s["date"] <= d)

    def signed(self, i):
        return -1 if i["kind"] == "out_refund" else 1


# ---- sales -------------------------------------------------------------------------------------------------------
@total(ODOO)
def orders_confirmed_count_by_month(b):
    return summed((month(o["confirmed"]), 1) for o in b.orders if o["confirmed"])


@total(ODOO)
def ordered_net_by_currency_and_month(b):
    return summed((o["currency"] + " " + month(o["confirmed"]), o["net"]) for o in b.orders if o["confirmed"])


@total(ODOO)
def ordered_net_by_team_fiscal_2026(b):
    return summed((o["team"], o["net"]) for o in b.orders if o["confirmed"] and FY[0] <= day(o["confirmed"]) <= FY[1])


@total(ODOO)
def orders_by_status(b):
    return summed((o["status"], 1) for o in b.orders)


@total(ODOO)
def ordered_quantity_in_stock_units_by_product(b):
    return summed((x["product"], x["qty"] * x["f"]) for o in b.orders if o["confirmed"] for x in o["lines"] if x["product"][:3] != "SRV")


@total(ODOO)
def invoiced_net_of_credits_usd_by_invoice_month(b):
    return summed((month(i["invoice_date"]), b.signed(i) * D(i["net_usd"])) for i in b.invoices)


@total(ODOO)
def invoiced_net_of_credits_by_currency_and_accounting_month(b):
    return summed((i["currency"] + " " + month(i["date"]), b.signed(i) * D(i["net"])) for i in b.invoices)


@total(ODOO)
def credit_notes_usd_by_team(b):
    return summed((i["team"], i["net_usd"]) for i in b.invoices if i["kind"] == "out_refund")


@total(ODOO)
def showroom_net_by_month(b):
    return summed((month(o["at"]), o["net"]) for o in b.by["pos_order"])


@total(ODOO)
def showroom_takings_by_method(b):
    return summed((o["paid"], o["total"]) for o in b.by["pos_order"])


# ---- books -------------------------------------------------------------------------------------------------------
@total(ODOO)
def trial_balance(b):
    return summed((a, v) for _, a, v, _ in b.gl)


@total(ODOO)
def posted_income_by_month(b):
    return summed((month(d), -v) for d, a, v, _ in b.gl if a[:2] in ("40", "44"))


@total(ODOO)
def posted_other_income_by_month(b):
    return summed((month(d), -v) for d, a, v, _ in b.gl if a[:2] == "45")


@total(ODOO)
def net_income_fiscal_2026(b):
    return {"net income": -sum(v for d, a, v, _ in b.gl if a[0] in "4567" and FY[0] <= d <= FY[1])}


@total(ODOO)
def expenses_by_account_fiscal_2026(b):
    return summed((a, v) for d, a, v, _ in b.gl if a[0] in "567" and FY[0] <= d <= FY[1])


@total(ODOO)
def cost_of_goods_sold_by_month(b):
    return summed((month(d), v) for d, a, v, _ in b.gl if a == "500000")


@total(ODOO)
def direct_income_entries_fiscal_2026(b):
    return {"direct": -sum(v for d, a, v, k in b.gl if k == "journal entry" and a[:2] == "40" and FY[0] <= d <= FY[1])}


@total(ODOO)
def unposted_income_entries(b):
    return summed((e["state"], -D(v)) for e in b.by["unposted_entry"] for a, v in e["lines"] if a[0] == "4")


@total(ODOO)
def exchange_gain_less_loss_by_month(b):
    return summed((month(d), -v) for d, a, v, k in b.gl if k == "exchange difference" and a in ("441000", "703000"))


@total(ODOO)
def receivable_now_by_currency(b):
    return summed((i["currency"], b.signed(i) * v) for i, v in b.open_on(b.invoices, "9999"))


@total(ODOO)
def receivable_on_2025_12_31_by_currency(b):
    return summed((i["currency"], b.signed(i) * v) for i, v in b.open_on(b.invoices, "2025-12-31"))


@total(ODOO)
def overdue_invoices_now_by_customer(b):
    return summed((i["customer"], v) for i, v in b.open_on(b.invoices, "9999")
                  if i["kind"] == "out_invoice" and i["currency"] == "USD" and i["due"] < "2026-05-31")


@total(ODOO)
def payable_now_by_currency(b):
    return summed((i["currency"], v) for i, v in b.open_on(b.by["bill"], "9999") if i["kind"] == "in_invoice")


@total(ODOO)
def bills_less_credits_usd_by_supplier(b):
    return summed((i["supplier"], D(i["net_usd"]) * (-1 if i["kind"] == "in_refund" else 1)) for i in b.by["bill"])


@total(ODOO)
def payments_received_by_currency_and_month(b):
    return summed((p["currency"] + " " + month(p["date"]), p["amount"]) for p in b.by["payment"] if p["direction"] == "in" and not p["supplier"])


# ---- bank --------------------------------------------------------------------------------------------------------
def statement_balances(b, d):
    out = {}
    for s in b.by["statement"]:
        if s["date"] <= d:
            out[s["bank"]] = D(s["balance"])
    return out


@total(ODOO)
def last_statement_balance_by_2025_09_30(b):
    return statement_balances(b, "2025-09-30")


@total(ODOO)
def last_statement_balance_by_2026_04_30(b):
    return statement_balances(b, "2026-04-30")


@total(ODOO)
def bank_transactions_up_to_each_date(b):
    return summed((t["bank"] + " " + d, t["amount"]) for d in ("2025-09-30", "2025-12-31", "2026-04-30")
                  for t in b.by["bank_txn"] if t["date"] <= d)


# ---- stock -------------------------------------------------------------------------------------------------------
def on_hand(b, d):
    inside = ("SPK", "SHOW", "TRANSIT")
    return summed((m["product"], m["qty"] * ((m["to"] in inside) - (m["from"] in inside))) for t, _, m in b.moves if t <= d)


@total(ODOO)
def stock_on_hand_now(b):
    return on_hand(b, "9999")


@total(ODOO)
def stock_on_hand_end_of_2025_12_31(b):
    return on_hand(b, "2025-12-31")


@total(ODOO)
def stock_in_showroom_now(b):
    return summed((m["product"], m["qty"] * ((m["to"] == "SHOW") - (m["from"] == "SHOW"))) for _, _, m in b.moves)


@total(ODOO)
def net_shipped_to_customers_by_product_fiscal_2026(b):
    return summed((m["product"], m["qty"] * ((m["to"] == "CUSTOMER") - (m["from"] == "CUSTOMER")))
                  for t, _, m in b.moves if FY[0] <= t <= FY[1])


@total(ODOO)
def count_corrections_by_product(b):
    return summed((m["product"], m["qty"] * (1 if m["from"] == "INVENTORY" else -1)) for _, r, m in b.moves if r == "cycle count")


@total(ODOO)
def units_received_by_product(b):
    return summed((m["product"], m["qty"]) for _, _, m in b.moves if m["from"] == "SUPPLIER")


@total(ODOO)
def purchases_ordered_by_currency(b):
    ok = {e["order"] for e in b.by["purchase_state"] if e["state"] == "purchase"}
    return summed((p["currency"], p["net"]) for p in b.by["purchase"] if p["order"] in ok)


# ==== subscriptions =================================================================================================
class Subs:
    def __init__(self, path):
        self.by = defaultdict(list)
        for e in read(path):
            self.by[e["ev"]].append(e)
        self.rate = {(e["currency"], e["month"][:7]): D(e["usd_per_unit"]) for e in self.by["rate"]}
        self.inv = {e["id"]: e for e in self.by["invoice"]}
        self.issued = [i for i in self.inv.values() if i["status"] not in ("draft", "void")]
        self.ends = []
        d = dt.date(2024, 8, 1)
        while d <= dt.date(2026, 6, 1):
            self.ends.append((d - dt.timedelta(days=1)).isoformat())
            d = dt.date(d.year + d.month // 12, d.month % 12 + 1, 1)

    def usd(self, v, cur, d):
        return D(v) * (1 if cur == "USD" else self.rate[(cur, month(d))])

    @staticmethod
    def running(s, d):
        return s["paid_from"] and s["paid_from"] <= d and (not s["ended_on"] or s["ended_on"] > d)

    def version(self, d):
        return [v for v in self.by["version"] if v["valid_from"] <= d and (not v["valid_to"] or v["valid_to"] > d)]


@total(SUBS)
def paid_subscriptions_at_month_end(s):
    return summed((d, 1) for d in s.ends for x in s.by["subscription"] if s.running(x, d))


@total(SUBS)
def customers_by_region_on_2025_12_31(s):
    return summed((v["region"], 1) for v in s.version("2025-12-31"))


@total(SUBS)
def seats_by_plan_on_2026_05_31(s):
    return summed((str(v["plan"]), v["seats"]) for v in s.version("2026-05-31"))


@total(SUBS)
def invoiced_before_tax_usd_by_month(s):
    return {k: money(v) for k, v in summed((month(i["issued_on"]), s.usd(i["subtotal"], i["currency"], i["issued_on"])) for i in s.issued).items()}


@total(SUBS)
def invoiced_before_tax_usd_by_region_at_the_time(s):
    return {k: money(v) for k, v in summed((i["region"], s.usd(i["subtotal"], i["currency"], i["issued_on"])) for i in s.issued).items()}


@total(SUBS)
def credited_before_tax_by_currency(s):
    return summed((c["currency"], c["amount"]) for c in s.by["credit_note"])


@total(SUBS)
def cash_received_by_currency_and_month(s):
    return summed((p["currency"] + " " + month(p["day"]), p["amount"]) for p in s.by["payment"] if p["status"] == "succeeded")


@total(SUBS)
def failed_charges_by_month(s):
    return summed((month(p["day"]), 1) for p in s.by["payment"] if p["status"] == "failed")


@total(SUBS)
def credits_used_by_month(s):
    return summed((month(u["day"]), u["credits"]) for u in s.by["usage"])


@total(SUBS)
def credits_left_on_2025_12_31(s):
    return {"credits": sum(D(b["balance"]) for b in s.by["balance"] if b["day"] == "2025-12-31" and b["written"])}


@total(SUBS)
def balance_rows_missing_between_first_and_last(s):
    seen = defaultdict(list)
    for b in s.by["balance"]:
        seen[b["customer"]].append(b["written"])
    gaps = 0
    for w in seen.values():                       # a gap at either end cannot be seen in the table
        if any(w):
            gaps += w[w.index(True):len(w) - w[::-1].index(True)].count(False)
    return {"rows": D(gaps)}


@total(SUBS)
def standing_cancellation_requests_by_month(s):
    return summed((month(c["day"]), 1) for c in s.by["cancellation"] if not c["withdrawn"])


@total(SUBS)
def unpaid_open_invoices_by_currency(s):
    got = summed((p["invoice"], p["amount"]) for p in s.by["payment"] if p["status"] == "succeeded")
    return summed((i["currency"], D(i["total"]) - got.get(i["id"], 0)) for i in s.inv.values() if i["status"] == "open")


@total(SUBS)
def new_paid_subscriptions_by_month(s):
    return summed((month(x["paid_from"]), 1) for x in s.by["subscription"] if x["paid_from"])


@total(SUBS)
def subscriptions_by_status(s):
    return summed((x["status"], 1) for x in s.by["subscription"])


def load(which, path):
    return (Books(path), ODOO) if which == "odoo" else (Subs(path), SUBS)


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    data, reg = load(sys.argv[1], sys.argv[2])
    print(json.dumps({n: {k: str(v) for k, v in sorted(reg[n](data).items())} for n in (sys.argv[3:] or reg)}, indent=1))
