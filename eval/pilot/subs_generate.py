#!/usr/bin/env python3
"""Generate the subscriptions database: Quillstone, Inc., an invented maker of knowledge-base software.

    python3 subs_generate.py --out DIR      # writes DIR/subs.sql (schema and data) and DIR/subs_ledger.jsonl

Pure Python, one seed, no database needed. The ledger holds the same events as the tables but is written
as they happen, so that expected answers can be computed from it without SQL (oracle.py).
"""
import argparse
import datetime as dt
import os
import random
from zoneinfo import ZoneInfo

from ledger import D, Ledger, money

HERE = os.path.dirname(os.path.abspath(__file__))
NY, UTC = ZoneInfo("America/New_York"), dt.timezone.utc
START, NOW = dt.date(2024, 7, 1), dt.date(2026, 5, 31)
DAY = dt.timedelta(days=1)
PLANS = [(1, "Starter", "starter", "month", True), (2, "Team", "team", "month", True), (3, "Team Annual", "team", "year", True),
         (4, "Business", "business", "month", True), (5, "Business Annual", "business", "year", True),
         (6, "Team Classic", "team", "month", False)]
# price per seat and interval in USD; the second price is in force from 1 September 2025
PRICE = {1: (12, 14), 2: (24, 27), 3: (240, 270), 4: (45, 49), 5: (450, 490), 6: (19, 19)}
NEW_PRICES = dt.date(2025, 9, 1)
CUR = {"USD": D(1), "EUR": D("0.95"), "GBP": D("0.82")}
TAX = {"GB": D(20), "DE": D(19), "FR": D(20), "NL": D(21)}
COUNTRY = {"North America": ["US", "US", "US", "US", "CA"], "EMEA": ["GB", "GB", "DE", "FR", "NL"], "APAC": ["AU", "SG", "JP"],
           "LATAM": ["BR", "MX", "CL"]}
A = ["Amber", "Beacon", "Cobalt", "Delta", "Evergreen", "Fathom", "Gable", "Harbor", "Indigo", "Jasper", "Keystone", "Lumen",
     "Meridian", "Nimbus", "Orchard", "Paragon", "Quarry", "Redwood", "Saffron", "Tidewater", "Umber", "Vantage", "Willow", "Zephyr",
     "Acorn", "Bluebird", "Cascade", "Driftwood", "Echo", "Foxglove", "Granary", "Hearth", "Ironwood", "Kestrel"]
B = ["Analytics", "Architects", "Biotech", "Capital", "Clinics", "Consulting", "Design", "Education", "Energy", "Foods", "Freight",
     "Insurance", "Labs", "Legal", "Logistics", "Media", "Partners", "Robotics", "Software", "Travel"]
IND = {"Analytics": "software", "Software": "software", "Robotics": "manufacturing", "Foods": "food", "Clinics": "health",
       "Biotech": "health", "Capital": "finance", "Insurance": "finance", "Legal": "professional services",
       "Consulting": "professional services", "Architects": "professional services", "Freight": "transport",
       "Logistics": "transport", "Education": "education", "Media": "media", "Travel": "travel"}


def add_months(d, n):
    y, m = divmod(d.year * 12 + d.month - 1 + n, 12)
    return dt.date(y, m + 1, d.day)          # billing days never exceed 28


def local(d, h):
    return (dt.datetime.combine(d, dt.time()) + dt.timedelta(seconds=int(h * 3600))).replace(tzinfo=NY).astimezone(UTC)


class Subs:
    def __init__(self, out, seed):
        self.rng = random.Random(seed)
        self.L = Ledger(os.path.join(out, "subs_ledger.jsonl"))
        self.t = {k: [] for k in ("exchange_rates", "plans", "plan_prices", "customers", "customer_versions", "subscriptions",
                                  "cancellations", "invoices", "credit_notes", "payments", "usage_events", "credit_balances")}
        self.rates = {}

    def add(self, table, *row):
        self.t[table].append(row)

    def next_id(self, table):
        return len(self.t[table]) + 1

    def price(self, plan, cur, d):
        return money(D(PRICE[plan][d >= NEW_PRICES]) * CUR[cur])

    def reference(self):
        rng = self.rng
        for cur, base in (("EUR", 1.075), ("GBP", 1.262)):
            m, v = START, base
            while m <= NOW:
                v += rng.uniform(-.012, .016)
                self.rates[(cur, m)] = D(round(v, 4))
                self.add("exchange_rates", cur, m, self.rates[(cur, m)])
                self.L("rate", currency=cur, month=m, usd_per_unit=self.rates[(cur, m)])
                m = add_months(m, 1)
        for p in PLANS:
            self.add("plans", *p)
        for p, (old, new) in PRICE.items():
            for cur in CUR:
                if old == new:
                    self.add("plan_prices", self.next_id("plan_prices"), p, cur, self.price(p, cur, START), dt.date(2023, 1, 1), None)
                else:
                    self.add("plan_prices", self.next_id("plan_prices"), p, cur, self.price(p, cur, START), dt.date(2023, 1, 1), NEW_PRICES)
                    self.add("plan_prices", self.next_id("plan_prices"), p, cur, self.price(p, cur, NEW_PRICES), NEW_PRICES, None)

    # ---- one customer from sign-up to today ------------------------------------------------------------------
    def customer(self, cid, name, ind, signed):
        rng = self.rng
        region = rng.choices(list(COUNTRY), [55, 27, 11, 7])[0]
        country = rng.choice(COUNTRY[region])
        cur = "GBP" if country == "GB" else ("EUR" if region == "EMEA" else "USD")
        c = {"id": cid, "name": name, "region": region, "country": country, "cur": cur, "industry": ind,
             "vat": TAX.get(country, D(0)), "seats": rng.choice([2, 3, 4, 5, 5, 8, 10, 12, 15, 20, 25, 40, 60]),
             "versions": [], "credits": rng.random() < .24}
        c["plan"] = rng.choices([1, 2, 3, 4, 5], [30, 28, 12, 20, 10])[0]
        if signed < dt.date(2024, 10, 1) and c["plan"] == 2:
            c["plan"] = 6                        # the older plan was still sold then
        c["method"] = "transfer" if c["plan"] in (4, 5) and rng.random() < .55 else "card"
        at = local(signed, rng.choice([rng.uniform(8, 18), rng.uniform(18, 23.9)]))
        subs = self.subscription(c, signed, trial=rng.random() < .7)
        # some come back months after leaving
        if subs and subs["ended"] and rng.random() < .22:
            back = subs["ended"] + dt.timedelta(days=rng.randint(40, 200))
            if back <= NOW and back.day <= 28 and not (back.year, back.month) == (2025, 8):
                c["plan"] = rng.choice([1, 2, 4])
                self.subscription(c, back, trial=False)
        self.add("customers", cid, name, ind, country, self.region_on(c, NOW) or c["region"], cur, c["method"], at)
        for v in c["versions"]:
            self.add("customer_versions", self.next_id("customer_versions"), cid, v["plan"], v["region"], v["seats"], v["from"], v["to"])
            self.L("version", customer=cid, plan=v["plan"], region=v["region"], seats=v["seats"], valid_from=v["from"], valid_to=v["to"])
        self.L("customer", id=cid, name=name, region_today=self.t["customers"][-1][4], country=country, currency=cur, at=at)
        if c["credits"] and subs and subs["paid"]:
            self.usage(c, subs)

    def region_on(self, c, d):
        past = [v for v in c["versions"] if v["from"] <= d]
        return past[-1]["region"] if past else None

    def change(self, c, d, **kw):
        """The customer's plan, region or seats change on day d."""
        last = c["versions"][-1]
        if last["from"] == d:
            last.update(kw)
        else:
            last["to"] = d
            c["versions"].append({**last, "from": d, "to": None, **kw})

    def subscription(self, c, start, trial):
        rng = self.rng
        sid = self.next_id("subscriptions")
        self.t["subscriptions"].append(None)      # filled in at the end
        s = {"id": sid, "trial": start if trial else None, "paid": start + 14 * DAY if trial else start, "ended": None}
        c["versions"].append({"plan": c["plan"], "region": c["region"], "seats": c["seats"], "from": start, "to": None})
        status = "active"
        if trial and (s["paid"] > NOW or rng.random() < .27):
            if s["paid"] > NOW:
                status, s["paid"] = "trialing", None
            else:
                status, s["ended"], s["paid"] = "trial_expired", s["paid"], None
                c["versions"][-1]["to"] = s["ended"]
            self.finish(c, s, status)
            return s
        if s["paid"].day > 28:
            s["paid"] = add_months(s["paid"].replace(day=1), 1)
        # a move to another sales region: planned separately from billing
        moves = []
        if rng.random() < .17:
            moves.append((s["paid"] + dt.timedelta(days=rng.randint(20, 420)), rng.choice([r for r in COUNTRY if r != c["region"]])))
        period, unpaid = s["paid"], 0
        while period <= NOW:
            plan = c["plan"]
            yearly = PLANS[plan - 1][3] == "year"
            nxt = add_months(period, 12 if yearly else 1)
            paid = self.invoice(c, s, period, nxt, plan)
            unpaid = 0 if paid else unpaid + 1
            for m in [m for m in moves if period < m[0] < nxt and m[0] <= NOW + dt.timedelta(days=40)]:
                self.change(c, m[0], region=m[1])
                if m[0] <= NOW:
                    c["region"] = m[1]
                moves.remove(m)
            status = "past_due" if unpaid else "active"
            if unpaid >= 3:                       # service stops after three unpaid periods
                s["ended"] = nxt
            hazard = .24 if yearly else .034
            if not s["ended"] and rng.random() < hazard:
                asked = period + dt.timedelta(days=rng.randint(1, (nxt - period).days - 1))
                if asked <= NOW:
                    back = asked + dt.timedelta(days=rng.randint(1, 9))
                    withdrawn = rng.random() < .16 and back < nxt and back <= NOW
                    self.cancel(s, asked, nxt, back if withdrawn else None)
                    if not withdrawn:
                        s["ended"] = nxt
            if s["ended"]:
                for v in c["versions"]:
                    if v["to"] is None:
                        v["to"] = s["ended"]
                if s["ended"] <= NOW:
                    status = "canceled"
                break
            if rng.random() < (.5 if yearly else .075) and nxt <= NOW + dt.timedelta(days=25):
                kw = {}
                if rng.random() < .3 and plan in (1, 2, 4, 6):
                    kw["plan"] = {1: 2, 2: rng.choice([1, 4, 3]), 4: rng.choice([5, 2]), 6: 2}[plan]
                else:
                    kw["seats"] = max(1, c["seats"] + rng.choice([-3, -2, -1, 1, 2, 3, 5, 10]))
                if kw.get("seats", 0) != c["seats"]:
                    self.change(c, nxt, **kw)
                    c.update(kw)
            period = nxt
        self.finish(c, s, status)
        return s

    def finish(self, c, s, status):
        if s["paid"] and s["paid"] > NOW:
            status = "scheduled"
        self.t["subscriptions"][s["id"] - 1] = (s["id"], c["id"], status, s["trial"], s["paid"], s["ended"])
        self.L("subscription", id=s["id"], customer=c["id"], status=status, trial=s["trial"], paid_from=s["paid"], ended_on=s["ended"])

    def cancel(self, s, asked, effective, withdrawn):
        rng = self.rng
        reason = rng.choice(["price", "price", "missing_feature", "switched_vendor", "closed_business", "other", None])
        at = local(asked, rng.uniform(7, 23.8))
        self.add("cancellations", self.next_id("cancellations"), s["id"], at, effective, reason,
                 local(withdrawn, rng.uniform(9, 17)) if withdrawn else None)
        self.L("cancellation", subscription=s["id"], at=at, day=asked, effective_on=effective, reason=reason, withdrawn=bool(withdrawn))

    # ---- invoices and payments ---------------------------------------------------------------------------------
    def invoice(self, c, s, d, nxt, plan, credits=None):
        """Returns False if the customer has not paid by now."""
        rng = self.rng
        iid = self.next_id("invoices")
        kind = "credits" if credits else "subscription"
        sub = credits if credits else money(self.price(plan, c["cur"], d) * c["seats"])
        tax = money(sub * c["vat"] / 100)
        total = sub + tax
        due = d if c["method"] == "card" else d + 30 * DAY
        status, paid_day, cn = "open", None, None
        pays = []
        x = rng.random()
        if d > NOW - 5 * DAY:                     # finalised by hand within a week
            status = "draft"
        elif x < .011 and not credits:
            status = "void"
        elif c["method"] == "card":
            # the nightly run charges cards at 21:30 New York time; a failed card is tried again
            for wait in (0, 3, 8):
                day = d + wait * DAY
                if day > NOW:
                    break
                good = rng.random() > (.075 if wait == 0 else .35)
                pays.append((local(day, 21.5 + rng.random() * .4), "succeeded" if good else "failed", total))
                if good:
                    status, paid_day = "paid", day
                    break
            else:
                status = "uncollectible"
        else:
            day = d + dt.timedelta(days=rng.choice([12, 20, 26, 29, 31, 35, 44, 61, 75]))
            if rng.random() < .025:
                status = "uncollectible" if d + 120 * DAY < NOW else "open"
            elif rng.random() < .07:              # in two parts
                part = money(total * D(rng.choice(["0.5", "0.4", "0.6"])))
                if day <= NOW:
                    pays.append((local(day, rng.uniform(9, 17)), "succeeded", part))
                day2 = day + 25 * DAY
                if day2 <= NOW:
                    pays.append((local(day2, rng.uniform(9, 17)), "succeeded", total - part))
                    status, paid_day = "paid", day2
            elif day <= NOW:
                pays.append((local(day, rng.uniform(9, 17)), "succeeded", total))
                status, paid_day = "paid", day
        if status == "paid" and rng.random() < .03:
            cd = paid_day + dt.timedelta(days=rng.randint(2, 45))
            if cd <= NOW:
                full = rng.random() < .3
                amt = sub if full else money(sub * D(rng.choice(["0.1", "0.2", "0.25", "0.5"])))
                cn = (cd, amt, tax if full else money(amt * c["vat"] / 100),
                      rng.choice(["outage", "billing_error"]) if not full else "goodwill_refund")
                if full and len(pays) and pays[-1][2] == total:
                    pays[-1] = (pays[-1][0], "refunded", total)
        number = None if status == "draft" else "Q-%05d" % (10000 + iid)
        self.add("invoices", iid, number, c["id"], None if credits else s["id"], kind, status, d, due, None if credits else d,
                 None if credits else nxt - DAY, None if credits else c["seats"], c["cur"], sub, tax, total)
        self.L("invoice", id=iid, customer=c["id"], subscription=s["id"] if not credits else None, kind=kind, status=status, issued_on=d,
               due_on=due, currency=c["cur"], subtotal=sub, tax=tax, total=total, plan=plan, region=self.region_on(c, d))
        for at, st, amt in pays:
            self.add("payments", self.next_id("payments"), iid, at, st, amt, c["method"])
            self.L("payment", invoice=iid, at=at, day=at.astimezone(NY).date(), status=st, amount=amt, currency=c["cur"])
        if cn:
            self.add("credit_notes", self.next_id("credit_notes"), iid, *cn)
            self.L("credit_note", invoice=iid, issued_on=cn[0], amount=cn[1], tax=cn[2], currency=c["cur"], reason=cn[3])
        return status not in ("uncollectible", "open") or due > NOW or status == "void"

    # ---- prepaid credits ------------------------------------------------------------------------------------------
    def usage(self, c, s):
        rng = self.rng
        end = min(s["ended"] or NOW + DAY, NOW + DAY)
        d = s["paid"] + dt.timedelta(days=rng.randint(0, 40))
        bal, per_day = D(0), rng.choice([.4, .8, 1.5, 2.5])
        size = D(rng.choice([1000, 2000, 5000]))
        while d < end:
            if bal < size / 5:
                buy = size
                self.invoice(c, s, d, None, None, credits=money(buy / 10))
                bal += buy
                self.L("credits_bought", customer=c["id"], day=d, credits=buy)
            if rng.random() < .92 or d.weekday() < 5:
                n = int(per_day * (1 if d.weekday() < 5 else .3) + rng.random())
                for _ in range(n):
                    f = rng.choices(["ai_answer", "bulk_export", "translation"], [70, 10, 20])[0]
                    used = D(round({"ai_answer": rng.uniform(1, 12), "bulk_export": rng.uniform(20, 90),
                                    "translation": rng.uniform(4, 30)}[f], 1))
                    at = local(d, rng.choice([rng.uniform(8, 19), rng.uniform(8, 19), rng.uniform(19, 23.98)]))
                    self.t["usage_events"].append((at, c["id"], f, used))
                    self.L("usage", customer=c["id"], at=at, day=d, feature=f, credits=used)
                    bal -= used
            self.L("balance", customer=c["id"], day=d, balance=bal, written=self.job(d, c["id"]))
            if self.job(d, c["id"]):
                self.add("credit_balances", c["id"], d, bal)
            d += DAY

    def job(self, d, cid):
        """Whether the nightly job wrote this row. It failed on some nights, and at times skipped a customer."""
        if d in self.down:
            return False
        return random.Random("%s-%s" % (d, cid)).random() > .012

    def run(self):
        rng = self.rng
        self.down = {dt.date(2024, 11, 30), dt.date(2025, 2, 28), dt.date(2025, 7, 6), dt.date(2025, 10, 31), dt.date(2026, 3, 31),
                     dt.date(2026, 4, 1)}
        d = START
        while d < NOW:
            if rng.random() < .008:
                self.down.add(d)
            d += DAY
        self.reference()
        names = ["%s %s" % (a, b) for a in A for b in B]
        rng.shuffle(names)
        cid = 0
        for _ in range(120):                      # moved over from the old billing system in the first four weeks
            self.sign(cid := cid + 1, names, START + dt.timedelta(days=rng.randint(0, 27)))
        d = START
        while d <= NOW and names:
            # the billing system was replaced in August 2025: no new accounts were opened that month
            if (d.year, d.month) != (2025, 8) and rng.random() < (.55 if d.weekday() > 4 else .75):
                self.sign(cid := cid + 1, names, d)
            d += DAY
        ev = sorted(self.t["usage_events"], key=lambda r: (r[0], r[1]))
        self.t["usage_events"] = [(i + 1, c, at, f, u) for i, (at, c, f, u) in enumerate(ev)]

    def sign(self, cid, names, d):
        if names:
            n = names.pop()
            ind = IND.get(n.split()[1])
            self.customer(cid, n, ind if self.rng.random() > .1 else None, d)


def cell(v):
    if v is None:
        return "\\N"
    if isinstance(v, bool):
        return "t" if v else "f"
    if isinstance(v, dt.datetime):
        return v.strftime("%Y-%m-%d %H:%M:%S+00")
    return str(v)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", required=True)
    ap.add_argument("--seed", type=int, default=20240701)
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    s = Subs(a.out, a.seed)
    s.run()
    s.L.tell()
    with open(os.path.join(HERE, "subs_schema.sql")) as f:
        schema = f.read()
    with open(os.path.join(a.out, "subs.sql"), "w", encoding="utf-8") as f:
        f.write(schema)
        for t, rows in s.t.items():
            f.write("\ncopy %s from stdin;\n" % t)
            for r in rows:
                f.write("\t".join(cell(v) for v in r) + "\n")
            f.write("\\.\n")
        for t, c in (("customer_versions", "customer_id"), ("subscriptions", "customer_id"), ("invoices", "customer_id"),
                     ("payments", "invoice_id"), ("usage_events", "customer_id"), ("usage_events", "occurred_at")):
            f.write("create index on %s (%s);\n" % (t, c))
        f.write("analyze;\n")
    for t, rows in s.t.items():
        print("%-20s %7d" % (t, len(rows)))


if __name__ == "__main__":
    main()
