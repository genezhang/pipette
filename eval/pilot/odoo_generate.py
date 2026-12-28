"""Fourteen months of one invented company's business, entered through Odoo 19's own ORM.

Runs inside `odoo shell` (see run_odoo.sh). A queue of events in local time drives everything: a quotation today
schedules its confirmation, that schedules the delivery, and so on. The clock both Odoo and PostgreSQL see is set to
each event's moment (odoo_env.sh), so documents carry the dates they would have had.

One commit per simulated day; the state is pickled first, so an interrupted run continues with the next day.
Everything random comes from one seeded generator.

Beside each call to Odoo the script writes to the ledger what it meant by it (ledger.py). `check()` compares Odoo's
figure with the script's at once and logs any difference to `mismatch.log`; it corrects nothing.
"""
import datetime as dt
import heapq
import logging
import math
import os
import pickle
import random
from zoneinfo import ZoneInfo

import odoo_catalog as C
from ledger import D, Ledger, line_net, line_tax, money
from odoo import Command, fields

PT, UTC = ZoneInfo(C.TZ), dt.timezone.utc
WORK = "/work"
PROD = {p[0]: p for p in C.PRODUCTS}
SRV = {s[0]: s for s in C.SERVICES}
START, END = dt.date.fromisoformat(C.START), dt.date.fromisoformat(C.END)
STATE = ("rng", "heap", "seq", "now", "r", "acc", "stock", "on_order", "bal", "pending", "unstated", "cust", "rates",
         "orders", "invs", "pos", "ses", "till", "sup_no", "stats", "pay_no", "fx_clear", "lock")


def month_end(d):
    return (d.replace(day=28) + dt.timedelta(days=4)).replace(day=1) - dt.timedelta(days=1)


def next_workday(d):
    while d.weekday() > 4:
        d += dt.timedelta(days=1)
    return d


class Gen:
    def __init__(self, env):
        ctx = dict(env.context, tz=C.TZ, tracking_disable=True, mail_create_nolog=True, mail_notrack=True,
                   mail_create_nosubscribe=True, mail_auto_subscribe_no_notify=True, lang="en_US")
        self.env0 = env
        self.env = env(user=env.ref("base.user_admin").id, context=ctx)
        self.rng = random.Random(int(os.environ.get("SEED") or C.SEED))
        self.heap, self.seq, self.rates = [], 0, {"CAD": [], "EUR": []}
        self.orders, self.invs, self.pos, self.ses, self.till = {}, {}, {}, None, D(0)
        self.sup_no, self.pay_no, self.stats, self.lock = 41000, 0, {}, None
        self.fx_clear = D(0)
        self.now = dt.datetime(2025, 3, 31, 8, 0)
        self.miss = open(WORK + "/mismatch.log", "a", encoding="utf-8")

    # ---- clock, queue, checks ---------------------------------------------------------------------------
    def clock(self, t):
        self.now = max(self.now + dt.timedelta(seconds=1), t)
        s = self.now.replace(tzinfo=PT).astimezone(UTC).strftime("%Y-%m-%d %H:%M:%S")
        with open("/clock/now", "w") as f:
            f.write(s + "\n")

    @property
    def today(self):
        return self.now.date()

    def at(self, d, kind, h=None, **kw):
        """Schedule an event on date d at local hour h (office hours if not given)."""
        h = self.rng.uniform(8.2, 17.3) if h is None else h
        t = dt.datetime.combine(d, dt.time()) + dt.timedelta(seconds=int(h * 3600))
        self.seq += 1
        heapq.heappush(self.heap, (max(t, self.now), self.seq, kind, kw))

    def after(self, days, kind, h=None, **kw):
        self.at(next_workday(self.today + dt.timedelta(days=days)), kind, h, **kw)

    def check(self, what, ours, theirs):
        if abs(D(ours) - D(round(theirs, 4))) > D("0.004"):
            self.miss.write("%s %s: script %s, odoo %s\n" % (self.now, what, ours, theirs))
            self.miss.flush()

    def count(self, k):
        self.stats[k] = self.stats.get(k, 0) + 1

    # ---- currency ---------------------------------------------------------------------------------------
    def set_rates(self, d):
        base = {"CAD": (1.438, -0.066, 0.012), "EUR": (0.925, -0.068, 0.009)}
        x = (d - dt.date(2025, 3, 31)).days / 426
        for cur, (a, slope, amp) in base.items():
            v = round(a + slope * x + amp * math.sin(x * 19 + len(cur) + a) + self.rng.uniform(-amp / 3, amp / 3), 4)
            self.env["res.currency.rate"].create({"currency_id": self.r[cur], "name": d, "company_rate": v,
                                                  "company_id": self.env.company.id})
            self.rates[cur].append((d, D(v)))
            self.L("rate", currency=cur, date=d, units_per_usd=D(v))

    def rate(self, cur, d):
        if cur == "USD":
            return D(1)
        return [v for day, v in self.rates[cur] if day <= d][-1]

    def usd(self, amt, cur, d):
        return money(D(amt) / self.rate(cur, d))

    def term(self, days):
        t = {0: "immediate", 15: "15days", 30: "30days"}[days]
        return self.env.ref("account.account_payment_term_" + t).id

    @staticmethod
    def sup_price(code):
        p = PROD[code]
        eur = C.SUPPLIERS[p[8]][1] == "EUR"
        return float(money(D(p[4]) * C.UOMS[p[7]][1] * (D("0.9") if eur else 1)))

    # ---- general ledger, as the script understands it -----------------------------------------------------
    def book(self, key, date, kind, lines, **kw):
        """A posted entry: lines are (account code, debit minus credit in USD)."""
        lines = [(a, money(v)) for a, v in lines if money(v) != 0]
        s = sum((v for _, v in lines), D(0))
        if s != 0:
            self.miss.write("%s entry %s does not balance: %s\n" % (self.now, key, s))
        self.L("entry", key=key, date=date, kind=kind, entered=self.now, lines=lines, **kw)

    # ---- stock ------------------------------------------------------------------------------------------
    def have(self, loc, code):
        return self.stock.get((loc, code), 0)

    def shift(self, code, qty, src, dst):
        for loc, s in ((src, -1), (dst, 1)):
            self.stock[(loc, code)] = self.stock.get((loc, code), 0) + s * qty
        return {"product": code, "qty": qty, "from": src, "to": dst}

    def adjust(self, code, loc, new_qty, why, moves):
        """A stock count: what is on the shelf replaces what the system says."""
        q = self.env["stock.quant"].with_context(inventory_mode=True).create({
            "product_id": self.r["prod"][code], "location_id": self.r["loc"][loc], "inventory_quantity": new_qty})
        q.with_context(inventory_name=why.capitalize()).action_apply_inventory()
        diff = new_qty - self.have(loc, code)
        if not diff:
            return D(0)
        moves.append(self.shift(code, abs(diff), "INVENTORY" if diff > 0 else loc, loc if diff > 0 else "INVENTORY"))
        val = money(D(PROD[code][4]) * diff)
        other = "301100" if why == "opening stock" else "508000"
        self.book("count-%s-%s-%s" % (self.today, loc, code), self.today, "stock count",
                  [("110100", val), (other, -val)], ref=why)
        return val

    # ---- bank -------------------------------------------------------------------------------------------
    def bank_line(self, bank, d, amt, ref, acct, partner=False, foreign=None, clear=None):
        """A transaction on a bank account, booked against `acct`. foreign=(currency, amount) for a payment in
        another currency; clear=(payment move id, its amount in USD) matches it to a payment made before."""
        cur = self.r["bank_cur"][bank]
        vals = {"journal_id": self.r["bank"][bank], "date": d, "payment_ref": ref, "amount": float(amt),
                "partner_id": partner, "counterpart_account_id": self.acc[acct]}
        if foreign:
            vals.update({"foreign_currency_id": self.r[foreign[0]], "amount_currency": float(foreign[1])})
        st = self.env["account.bank.statement.line"].create(vals)
        usd = self.usd(amt, cur, d)
        self.book("st-%d" % st.id, d, "bank", [(self.r["bank_acct"][bank], usd), (acct, -usd)], ref=ref)
        self.bal[bank] += D(amt)
        self.unstated[bank].append((d, st.id, D(amt)))
        self.L("bank_txn", bank=bank, date=d, amount=D(amt), currency=cur, ref=ref, entered=self.now)
        self.count("bank transactions")
        if clear:
            move, booked = clear
            aid = self.acc[acct]
            a = self.env["account.move"].browse(move).line_ids.filtered(lambda l: l.account_id.id == aid)
            b = st.move_id.line_ids.filtered(lambda l: l.account_id.id == aid)
            (a + b).reconcile()
            cur2, a2 = foreign or (cur, D(amt))
            one = {"open": abs(a2), "total": abs(a2), "open_usd": abs(booked), "total_usd": abs(booked)}
            two = {"open": abs(a2), "total": abs(a2), "open_usd": abs(usd), "total_usd": abs(usd)}
            pair = (one, two) if amt > 0 else (two, one)
            self.match(acct, cur2, pair[0], pair[1], d, "st-%d" % st.id)
        return st

    def match(self, acct, cur, deb, cre, d, key):
        """Set a debit against a credit on one account, the way Odoo does. In a foreign currency each side is worth
        what it was booked at; the part that does not meet is an exchange loss (debit side) or gain (credit side)."""
        take = min(deb["open"], cre["open"])
        if cur == "USD":
            for x in (deb, cre):
                x["open"] -= take
                x["open_usd"] -= take
            return take
        half = D("0.005")

        def worth(x):
            rate = x["total"] / x["total_usd"]
            return [money((take + e) / rate) for e in (-half, D(0), half)]
        wd, wc = worth(deb), worth(cre)
        pd, pc = min(wd[1], deb["open_usd"]), min(wc[1], cre["open_usd"])
        part = min(pd, pc)
        if wc[0] <= pd <= wc[2] and wd[0] <= pc <= wd[2]:        # equal but for rounding
            part = pd = pc = min(deb["open_usd"], cre["open_usd"])
        loss = deb["open_usd"] - part if take == deb["open"] else max(pd - part, D(0))
        gain = cre["open_usd"] - part if take == cre["open"] else max(pc - part, D(0))
        for x, extra in ((deb, loss), (cre, gain)):
            x["open"] -= take
            x["open_usd"] -= part + extra
        lines = []
        for v in (loss, -gain):                    # positive: a loss
            if v:
                lines += [(acct, -v), ("703000" if v > 0 else "441000", v)]
        if lines:
            self.book("fx-" + key, self.period_date(d), "exchange difference", lines)
            self.count("exchange differences")
        return take

    def period_date(self, d):
        """Odoo's rule for entries it dates itself: an earlier month's entry goes to that month's last day."""
        if (self.today.year, self.today.month) > (d.year, d.month):
            return month_end(d)
        return max(d, self.today)

    def statement(self, bank, d):
        """The bank's statement up to and including d, with the closing balance the bank printed on it."""
        lines = [x for x in self.unstated[bank] if x[0] <= d]
        self.unstated[bank] = [x for x in self.unstated[bank] if x[0] > d]
        if not lines:
            return
        end = self.bal[bank] - sum((x[2] for x in self.unstated[bank]), D(0))
        start = end - sum((x[2] for x in lines), D(0))
        s = self.env["account.bank.statement"].create({
            "name": "%s %s" % (self.env["account.journal"].browse(self.r["bank"][bank]).code, d),
            "line_ids": [Command.set([x[1] for x in lines])]})
        s.write({"date": d, "balance_start": float(start), "balance_end_real": float(end)})
        self.L("statement", bank=bank, date=d, balance=end, currency=self.r["bank_cur"][bank], entered=self.now)
        self.count("bank statements")

    def expect_bank(self, bank, d, amt, ref, acct, **kw):
        """Goes through the bank on date d; typed in or imported the next working morning."""
        self.pending.append((d, self.seq, bank, amt, ref, acct, kw))

    def ev_feed(self):
        due = sorted([p for p in self.pending if p[0] < self.today], key=lambda p: (p[0], p[1]))
        self.pending = [p for p in self.pending if p[0] >= self.today]
        for d, _, bank, amt, ref, acct, kw in due:
            if callable(amt) or amt is None:      # sweep: whatever is there above a floor
                amt = kw.pop("sign") * kw.pop("base")
            self.bank_line(bank, d, amt, ref, acct, **kw)

    # ---- misc entries ------------------------------------------------------------------------------------
    def misc(self, d, ref, lines, state="posted", by_name=None):
        """A journal entry typed in by the bookkeeper. lines: (account, debit minus credit)."""
        m = self.env["account.move"].create({
            "move_type": "entry", "journal_id": self.r["misc"], "date": d, "ref": ref,
            "line_ids": [Command.create({"account_id": self.acc[a], "name": ref, "debit": float(max(D(v), 0)),
                                         "credit": float(max(-D(v), 0))}) for a, v in lines]})
        if state == "posted":
            m.action_post()
            self.book("m-%d" % m.id, d, "journal entry", lines, ref=ref)
        elif state == "cancel":
            m.button_cancel()
        if state != "posted":
            self.L("unposted_entry", state=state, date=d, ref=ref, lines=[(a, D(v)) for a, v in lines])
        self.count("journal entries " + state)
        return m

    # ---- days -------------------------------------------------------------------------------------------
    def ev_day(self):
        d, rng = self.today, self.rng
        last = d == month_end(d)
        if d.weekday() == 0:
            self.set_rates(d)
        # demand
        season = C.SEASON[d.month]
        for team, per_week in C.RATE_PER_WEEK.items():
            if team != "Online Store" and d.weekday() > 4:
                continue
            lam = per_week * season / (7 if team == "Online Store" else 5)
            n = int(lam) + (rng.random() < lam - int(lam))
            if team == "Online Store" and last:
                n += rng.choice([2, 3, 4])         # end-of-month promotion mail goes out in the evening
            for k in range(n):
                h = (rng.uniform(9, 17) if rng.random() < .45 else rng.uniform(17, 23.7)) if team == "Online Store" else None
                if team == "Online Store" and last and k >= n - 2:
                    h = rng.uniform(17.2, 23.9)
                self.at(d, "quote", h, team=team)
        if d.weekday() < 5:
            self.at(d, "feed", 7.5)
        if d.weekday() == 0:
            self.at(d, "replenish", 8.6)
        # showroom: Tuesday to Saturday, late opening on Thursdays and on the last day of a month
        if 1 <= d.weekday() <= 5 and (d.year, d.month) != C.SHOWROOM_OFF:
            late = d.weekday() == 3 or last
            shut = 20.4 if late else 18.2
            self.at(d, "pos_open", 9.8)
            for _ in range(max(1, round(rng.gauss(4.6 * season + (2 if d.weekday() == 5 else 0), 1.4)))):
                self.at(d, "pos_sale", rng.uniform(10.1, shut - .25))
            self.at(d, "pos_close", shut)
        self.routine(d, last)

    def routine(self, d, last):
        rng, wd = self.rng, next_workday
        first = d.replace(day=1)
        if d.day == 1:
            for name, (acct, lo, hi, day) in C.SERVICE_VENDORS.items():
                self.at(wd(d + dt.timedelta(days=day)), "service_bill", vendor=name, acct=acct,
                        amt=money(rng.uniform(lo, hi)), month=first)
            self.at(wd(d + dt.timedelta(days=2)), "count_stock", 7.8, n=rng.choice([5, 6, 7, 8]))
            self.at(wd(d + dt.timedelta(days=7)), "lock", 17.4, upto=d - dt.timedelta(days=1))
            self.expect_bank("CHK", wd(d + dt.timedelta(days=4)), D(1450), "Sublease, west bay", "452000")
            for nm, days in (("Clinic fees, partner guides", 19), ("Consignment settlement", 23)):
                if rng.random() < .7:
                    acct = "401000" if "Clinic" in nm else "400000"
                    amt = money(rng.uniform(380, 1900))
                    self.at(wd(d + dt.timedelta(days=days)), "income_entry", ref=nm, acct=acct, amt=amt)
        pay = d.day == 15 or last
        if pay:                                   # payroll: accrued on the day, paid two working days later
            gross = money(rng.uniform(11300, 12400) * (1.12 if d.month in (6, 7, 11, 12) else 1))
            taxes = money(gross * D("0.0765"))
            self.at(d, "payroll", 16.5, gross=gross, taxes=taxes)
        if last:
            self.at(d, "month_end", 17.6)
        if d.day == 20 and d.month in (4, 7, 10, 1):
            self.at(wd(d), "sales_tax")
        # bank statements arrive on the bank's own days, and are typed in one to four days later
        if last and (d.year, d.month) != (2025, 9):
            self.at(wd(d + dt.timedelta(days=rng.choice([1, 2, 3, 4]))), "statement", 10.5, bank="CHK", date=d)
        if d.day == 15:
            if (d.year, d.month) not in ((2025, 12), (2026, 3)):
                self.at(wd(d + dt.timedelta(days=rng.choice([2, 3, 4]))), "statement", 10.6, bank="SAV", date=d)
            self.expect_bank("SAV", d, money(self.bal["SAV"] * D("0.0032")), "Interest", "451000")
        if d.day == 25 and (d.year, d.month) not in ((2025, 8),):
            self.at(wd(d + dt.timedelta(days=rng.choice([2, 3, 5]))), "statement", 10.7, bank="CAD", date=d)
        if d.weekday() == 4 and rng.random() > .14:
            self.at(d + dt.timedelta(days=3), "statement", 10.8, bank="MER", date=d)
        if d.weekday() == 1:
            self.at(d, "sweep", 9.1)
        if d.day == 27:
            self.at(wd(d), "bank_fees", 9.2)
        if d.day == 11 and d.month in (6, 9, 12, 3):
            self.at(wd(d), "fx_transfer", 9.4)
        if d == dt.date(2025, 12, 17):
            self.expect_bank("CHK", d, D(-30000), "Dividend to shareholders", "302000")
        if d.day == 22 and d.month in (7, 1):
            self.at(wd(d), "savings", 9.5)

    def ev_payroll(self, gross, taxes):
        self.misc(self.today, "Payroll %s" % self.today,
                  [("611000", gross), ("616000", taxes), ("230000", -gross), ("230200", -taxes)])
        d = next_workday(self.today + dt.timedelta(days=2))
        self.expect_bank("CHK", d, -gross, "Payroll transfer", "230000")
        self.expect_bank("CHK", next_workday(d + dt.timedelta(days=5)), -taxes, "Payroll tax deposit", "230200")

    def ev_income_entry(self, ref, acct, amt):
        # settled outside invoicing: the partner nets it against what we owe, or pays by transfer
        self.misc(self.today, ref, [("213000", amt), (acct, -amt)])
        self.expect_bank("CHK", next_workday(self.today + dt.timedelta(days=6)), amt, ref, "213000")

    def ev_month_end(self):
        d, rng = self.today, self.rng
        self.misc(d, "Depreciation %s" % d.strftime("%b %Y"), [("641500", 925), ("151000", -925)])
        self.misc(d, "Insurance, monthly share", [("655300", 310), ("128000", -310)])
        util = money(rng.uniform(500, 900))
        self.misc(d, "Accrual: goods in, freight not yet billed", [("652000", util), ("213000", -util)])
        self.at(next_workday(d + dt.timedelta(days=1)), "misc_entry", 8.4, ref="Reversal: freight accrual",
                lines=[("652000", -util), ("213000", util)])
        if d.month in (1, 4, 7, 10):              # fiscal quarter ends
            reb = money(rng.uniform(1800, 4200))
            self.misc(d, "Wholesale rebates, quarter to %s" % d, [("409000", reb), ("213000", -reb)])
            self.expect_bank("CHK", next_workday(d + dt.timedelta(days=21)), -reb, "Rebate payout", "213000")
        if d.month in (5, 11):
            self.expect_bank("CHK", next_workday(d + dt.timedelta(days=5)), D(-1860), "Insurance, six months", "128000")
        # entries that were prepared and are waiting for something, or were dropped
        x = rng.random()
        if x < .75:
            v = money(rng.uniform(2500, 21000))
            ref, acct, other = rng.choice([("Bonus accrual, to be approved", "611000", "230000"),
                                           ("Trade-show costs, receipts missing", "673000", "213000"),
                                           ("Consignment sales, statement not received", "400000", "213000"),
                                           ("Clinic fees, awaiting confirmation", "401000", "213000")])
            s = -1 if acct.startswith("4") else 1
            self.misc(d, ref, [(acct, s * v), (other, -s * v)], state="draft")
        if x > .55:
            v = money(rng.uniform(900, 6400))
            self.misc(d, "Entered twice, cancelled", [("673000", v), ("213000", -v)], state="cancel")

    def ev_misc_entry(self, ref, lines):
        self.misc(self.today, ref, lines)

    def ev_sales_tax(self):
        q_end = self.today.replace(day=1) - dt.timedelta(days=1)
        q_start = (q_end.replace(day=1) - dt.timedelta(days=62)).replace(day=1)
        amt = D(0)
        for key, (d, v) in self.pos.get("tax", {}).items():
            if q_start <= d <= q_end:
                amt += v
        if amt > 0:
            self.expect_bank("CHK", self.today, -amt, "Sales tax return, quarter to %s" % q_end, "251000")

    def owe_tax(self, key, d, v):
        self.pos.setdefault("tax", {})[key] = (d, v)

    def ev_sweep(self):
        """Tuesday: card takings go from the merchant account to checking, arriving the next day."""
        amt = (self.bal["MER"] - 500) // 10 * 10
        if amt > 500:
            self.expect_bank("MER", self.today, -amt, "Transfer to checking", "101701")
            self.expect_bank("CHK", next_workday(self.today + dt.timedelta(days=1)), amt, "Transfer from merchant account",
                             "101701")

    def ev_bank_fees(self):
        rng = self.rng
        self.expect_bank("MER", self.today, -money(rng.uniform(240, 420)), "Card processing fees", "650000")
        self.expect_bank("CHK", self.today, D(-65), "Account maintenance fee", "650000")
        self.expect_bank("CAD", self.today, D(-30), "Frais mensuels / monthly fee", "650000")

    def ev_savings(self):
        amt = D(12000) if self.bal["CHK"] > 120000 else D(-9000)
        self.expect_bank("CHK", self.today, -amt, "Transfer savings", "101701")
        self.expect_bank("SAV", next_workday(self.today + dt.timedelta(days=1)), amt, "Transfer checking", "101701")

    def ev_fx_transfer(self):
        """Canadian dollars are sold to the US checking account; the bank keeps a margin, booked as a loss."""
        amt = (self.bal["CAD"] - 6000) // 1000 * 1000
        if amt < 3000:
            return
        d2 = next_workday(self.today + dt.timedelta(days=2))
        booked = self.usd(amt, "CAD", self.today)
        got = money(booked * D("0.9915"))
        self.expect_bank("CAD", self.today, -amt, "FX sale to US checking", "101701")
        self.expect_bank("CHK", d2, got, "FX purchase CAD %s" % amt, "101701")
        self.at(next_workday(d2 + dt.timedelta(days=1)), "misc_entry", 11.0, ref="Bank margin on FX sale",
                lines=[("703000", booked - got), ("101701", got - booked)])

    def ev_lock(self, upto):
        """Sales are closed a week into the month: an older invoice still goes in, but on a later accounting date."""
        self.env.company.sale_lock_date = upto
        self.lock = upto

    def ev_statement(self, bank, date):
        self.statement(bank, date)

    def ev_service_bill(self, vendor, acct, amt, month):
        rng = self.rng
        inv_date = self.today - dt.timedelta(days=rng.choice([0, 1, 2, 3, 5]))
        self.sup_no += rng.randint(1, 40)
        self.bill(vendor, inv_date, "USD", [(None, 1, amt, acct, "%s, %s" % (vendor, month.strftime("%B %Y")))],
                  "S-%d" % self.sup_no, draft=rng.random() < .04)
        if rng.random() < .1:                      # overcharged: the supplier credits part of it and pays it back
            self.after(rng.randint(6, 30), "supplier_credit", vendor=vendor, acct=acct, amt=money(amt * D(rng.choice(["0.1", "0.2", "0.35"]))))

    def ev_supplier_credit(self, vendor, acct, amt):
        self.sup_no += self.rng.randint(1, 40)
        self.bill(vendor, self.today, "USD", [(None, 1, amt, acct, "%s, credit" % vendor)], "CR-%d" % self.sup_no, refund=True)

    # ---- quotations and orders ----------------------------------------------------------------------------
    def pick_products(self, team, k):
        rng, d = self.rng, self.today
        off = (d.year, d.month) == C.CATEGORY_OFF[1:] or (      # a June quotation could still be confirmed in July
            team != "Showroom" and (d.year, d.month + 1) == C.CATEGORY_OFF[1:])
        ws = []
        for p in C.PRODUCTS:
            w = p[9] * (C.SNOW_SEASON[d.month] if p[2] == 5 else 1)
            ws.append(0 if (off and p[2] == 5) else w)
        out = []
        while len(out) < k:
            p = rng.choices(C.PRODUCTS, ws)[0]
            if p[0] not in out:
                out.append(p[0])
        return out

    def ev_quote(self, team):
        rng, env, r = self.rng, self.env, self.r
        c = rng.choices(self.cust[team], [x["weight"] for x in self.cust[team]])[0]
        retail = team == "Online Store"
        cur = c["cur"]
        taxp = C.GST_TAX if c["country"] == "CA" else (C.NV_TAX if retail and c["state"] == "NV" else None)
        tax_id = {C.GST_TAX: r["tax"]["GST"], C.NV_TAX: r["tax"]["NV"], None: None}[taxp]
        lines = []
        for code in self.pick_products(team, rng.choice([1, 1, 1, 2, 2, 3]) if retail else rng.choice([1, 2, 2, 3, 3, 4, 5])):
            p = PROD[code]
            uom, f = p[3], 1
            price = D(p[5] if retail else p[6])
            if p[3] == "ft":
                qty = rng.choice([20, 30, 50, 60, 100]) if retail else rng.choice([150, 200, 300, 600])
            elif retail:
                qty = rng.choice([1, 1, 1, 2]) * (4 if p[4] < 5 else 1)
            else:
                qty = rng.choice([3, 4, 6, 8, 10, 12, 15]) * (6 if p[4] < 5 else 1)
                if p[4] > 80:
                    qty = max(2, qty // 3)
                if p[4] < 20 and rng.random() < .4:       # small goods are also sold by the dozen, a little cheaper
                    uom, f = "dozen", 12
                    qty, price = rng.choice([1, 2, 2, 3, 4]) * (4 if p[4] < 3 else 1), money(price * 12 * D("0.95"))
            if cur == "CAD":
                price = money(D(round(price * D("1.41") * 2)) / 2) if price > 5 else money(price * D("1.41"))
            disc = 0 if retail else rng.choice([0, 0, 0, 0, 5, 10])
            if retail and rng.random() < .1:
                disc = 15
            lines.append({"product": code, "qty": qty, "uom": uom, "f": f, "price": price, "disc": disc})
        if not retail and rng.random() < .1:
            lines.append({"product": "SRV-902", "qty": 1, "uom": "unit", "f": 1, "disc": 0,
                          "price": D(350) if cur == "USD" else D(490)})
        if rng.random() < (.25 if not retail else .12):
            lines.append({"product": rng.choice(["SRV-903", "SRV-901"]) if retail else "SRV-903", "qty": 1, "uom": "unit",
                          "f": 1, "disc": 0, "price": D("45") if not retail else D("14.50")})
        for x in lines:
            x["net"] = line_net(x["qty"], x["price"], x["disc"])
            x["tax"] = line_tax(x["net"], taxp) if taxp and x["product"] in PROD else D(0)
            x["done"] = x["inv"] = 0
        cmds = []
        for i, x in enumerate(lines):
            if i == 0 and not retail and len(lines) > 3 and rng.random() < .5:
                cmds.append(Command.create({"display_type": "line_section", "name": "Spring programme" if self.today.month < 7
                                            else "Fall programme"}))
            cmds.append(Command.create({
                "product_id": r["prod"][x["product"]], "product_uom_qty": x["qty"], "price_unit": float(x["price"]),
                "product_uom_id": r["hour"] if x["product"] == "SRV-901" else r["uom"][x["uom"]],
                "discount": x["disc"], "tax_ids": [Command.set([tax_id] if tax_id and x["product"] in PROD else [])]}))
        if not retail and rng.random() < .12:
            cmds.append(Command.create({"display_type": "line_note", "name": "Deliver to the loading dock, call ahead."}))
        so = env["sale.order"].create({
            "partner_id": c["order_as"], "team_id": r["team"][team], "user_id": r["user"][c["rep"]],
            "pricelist_id": r["pl"][cur], "payment_term_id": self.term(c["terms"]), "warehouse_id": r["wh"],
            "client_order_ref": False if retail else "PO-%d" % rng.randint(1000, 99999), "order_line": cmds})
        if not retail and rng.random() < .3:
            so.opportunity_id = env["crm.lead"].create({
                "name": "%s: %s" % (c["name"], rng.choice(["seasonal order", "restock", "new store", "trial order"])),
                "type": "opportunity", "partner_id": c["id"], "team_id": r["team"][team],
                "user_id": r["user"][c["rep"]], "expected_revenue": float(so.amount_untaxed)}).id
            self.count("opportunities")
        net, tx = sum((x["net"] for x in lines), D(0)), sum((x["tax"] for x in lines), D(0))
        self.check("order %s net" % so.name, net, so.amount_untaxed)
        self.check("order %s tax" % so.name, tx, so.amount_tax)
        sol = so.order_line.filtered(lambda l: not l.display_type)
        for x, l in zip(lines, sol):
            x["sol"] = l.id
        self.orders[so.id] = {"name": so.name, "c": c, "lines": lines, "cur": cur, "team": team, "taxp": taxp,
                              "tax_id": tax_id, "state": "draft", "picks": []}
        self.L("quotation", order=so.name, at=self.now, team=team, customer=c["name"], state=c["state"],
               country=c["country"], currency=cur, rep=c["rep"], net=net, tax=tx,
               lines=[{k: x[k] for k in ("product", "qty", "uom", "f", "price", "disc", "net", "tax")} for x in lines])
        self.count("quotations")
        if retail:
            if rng.random() < .97:
                self.ev_confirm(so.id)
            return
        if rng.random() < .7:
            self.after(rng.choice([0, 0, 1]), "send", oid=so.id)
        x = rng.random()
        if x < .76:
            d = next_workday(self.today + dt.timedelta(days=rng.choice([0, 0, 1, 1, 2, 3, 5, 8, 13, 20])))
            if team == C.TEAM_OFF[0] and (d.year, d.month) == C.TEAM_OFF[1:]:
                d = next_workday(dt.date(C.TEAM_OFF[1], C.TEAM_OFF[2] + 1, 2) + dt.timedelta(days=rng.randint(0, 6)))
            late = d == month_end(d) or rng.random() < .12       # reps confirm from home in the evening
            self.at(d, "confirm", rng.uniform(17.3, 22.5) if late else None, oid=so.id)
        elif x < .88:
            self.after(rng.randint(5, 30), "cancel_order", oid=so.id)

    def ev_send(self, oid):
        o = self.orders[oid]
        if o["state"] == "draft":
            self.env["sale.order"].browse(oid).action_quotation_sent()
            o["state"] = "sent"
            self.L("order_state", order=o["name"], state="sent", at=self.now)

    def ev_cancel_order(self, oid):
        o = self.orders[oid]
        if o["state"] == "cancel" or any(x["done"] or x["inv"] for x in o["lines"]):
            return
        self.env["sale.order"].browse(oid)._action_cancel()
        lead = self.env["sale.order"].browse(oid).opportunity_id
        if lead and o["state"] != "sale":          # a won opportunity stays won
            lead.action_set_lost()
        was, o["state"] = o["state"], "cancel"
        self.L("order_state", order=o["name"], state="cancel", at=self.now, was=was)
        self.count("orders cancelled" if was == "sale" else "quotations cancelled")

    def ev_confirm(self, oid):
        o, rng = self.orders[oid], self.rng
        if o["state"] in ("sale", "cancel"):
            return
        so = self.env["sale.order"].browse(oid)
        so.action_confirm()
        if so.opportunity_id:
            so.opportunity_id.action_set_won()
        o["state"] = "sale"
        self.L("order_state", order=o["name"], state="sale", at=self.now)
        self.count("orders confirmed")
        if rng.random() < (.05 if o["team"] != "Online Store" else .02):
            self.after(rng.choice([0, 1, 1, 2]), "cancel_order", oid=oid)
            return
        if o["team"] == "Online Store":
            self.after(rng.choice([1, 1, 2, 3]), "deliver", oid=oid)
        else:
            self.after(rng.choice([1, 2, 2, 3, 4, 6, 9]), "deliver", oid=oid)

    # ---- deliveries -------------------------------------------------------------------------------------
    def ev_deliver(self, oid, tries=0):
        o, rng = self.orders[oid], self.rng
        if o["state"] != "sale":
            return
        so = self.env["sale.order"].browse(oid)
        pick = so.picking_ids.filtered(lambda p: p.state not in ("done", "cancel") and p.picking_type_code == "outgoing")[:1]
        want = [x for x in o["lines"] if x["product"] in PROD and x["done"] < x["qty"]]
        if not want:                              # services only
            if any(x["inv"] < x["qty"] for x in o["lines"]):
                self.after(1, "invoice", oid=oid)
            return
        part = o["team"] != "Online Store" and rng.random() < (.24 if tries == 0 else .1)
        if tries >= 2 and rng.random() < .3:      # the customer no longer wants the rest
            pick.action_cancel()
            self.L("backorder_cancelled", order=o["name"], at=self.now)
            self.count("backorders cancelled")
            return
        ship = []
        for i, x in enumerate(want):
            q = x["qty"] - x["done"]
            if part and (i % 2 == 0 or len(want) == 1):
                q = q // 2 if q > 1 else (0 if len(want) > 1 else q)
            q = min(q, self.have("SPK", x["product"]) // x["f"])
            ship.append(q)
        if sum(ship) == 0:
            if tries < 6:
                self.after(rng.randint(4, 9), "deliver", oid=oid, tries=tries + 1)
            return
        moves, rec = [], {}
        for x, q in zip(want, ship):
            mv = pick.move_ids.filtered(lambda m: m.sale_line_id.id == x["sol"] and m.state not in ("done", "cancel"))
            per = {self.r["uom"][x["uom"]]: 1}.get(mv.product_uom.id, x["f"])
            mv.quantity = q * per
            mv.picked = bool(q)
            if q:
                moves.append(self.shift(x["product"], q * x["f"], "SPK", "CUSTOMER"))
                x["done"] += q
                rec[x["sol"]] = q
        self.validate(pick)
        o["picks"].append((pick.id, rec))
        self.L("stock", doc=pick.name, reason="delivery", order=o["name"], at=self.now, moves=moves)
        self.count("deliveries")
        if any(x["done"] < x["qty"] for x in want):
            self.count("partial deliveries")
            self.after(rng.randint(5, 24), "deliver", oid=oid, tries=tries + 1)
        lag = rng.choice([0, 0, 0, 1, 1, 2, 3]) if rng.random() < .87 else rng.randint(9, 20)
        self.after(lag, "invoice", oid=oid, shipped=self.today)

    def validate(self, pick):
        res = pick.with_context(skip_backorder=True, skip_sms=True, skip_expired=True).button_validate()
        if pick.state != "done":
            self.miss.write("%s picking %s not done: %s\n" % (self.now, pick.name, res))

    # ---- customer invoices --------------------------------------------------------------------------------
    def ev_invoice(self, oid, shipped=None):
        o, rng = self.orders[oid], self.rng
        todo = []
        for x in o["lines"]:
            q = (x["done"] if x["product"] in PROD else x["qty"]) - x["inv"]
            if q > 0:
                todo.append((x, q))
        if not todo or o["state"] != "sale":
            return
        inv = self.env["sale.order"].browse(oid)._create_invoices()
        lines = []
        for x, q in todo:
            net = line_net(q, x["price"], x["disc"])
            lines.append({"product": x["product"], "qty": q, "uom": x["uom"], "f": x["f"], "price": x["price"], "disc": x["disc"],
                          "net": net, "tax": line_tax(net, o["taxp"]) if o["taxp"] and x["product"] in PROD else D(0),
                          "sol": x["sol"]})
            x["inv"] += q
        self.invs[inv.id] = {"kind": "out_invoice", "cur": o["cur"], "lines": lines, "oid": oid, "c": o["c"], "state": "draft", "made": self.today,
                             "team": o["team"], "order": o["name"]}
        # a late one is dated the day the goods left
        inv_date = shipped if shipped and (self.today - shipped).days > 6 and rng.random() < .75 else None
        self.count("customer invoices")
        x = rng.random()
        if x < .035:
            self.L("draft_invoice", id=inv.id, order=o["name"], at=self.now)
            if x < .022:
                self.after(rng.randint(4, 40), "post", mid=inv.id)
            elif x < .029:
                self.after(rng.randint(3, 15), "drop", mid=inv.id)
            return
        self.ev_post(inv.id, inv_date)

    def ev_drop(self, mid):
        """A draft that turned out not to be needed; the order is invoiced again."""
        m = self.invs[mid]
        self.env["account.move"].browse(mid).button_cancel()
        self.void(m)
        self.L("invoice_state", id=mid, state="cancel", was="draft", at=self.now)
        self.count("invoices cancelled")
        self.after(1, "invoice", oid=m["oid"])

    def void(self, m):
        m["state"] = "cancel"
        for l in m["lines"]:
            for x in self.orders[m["oid"]]["lines"]:
                if x["sol"] == l["sol"]:
                    x["inv"] -= l["qty"]

    def cogs(self, lines, sign=1):
        t = D(0)
        for l in lines:
            if l.get("product") in PROD:
                t += money(D(PROD[l["product"]][4]) * l["qty"] * l["f"])
        return [("500000", sign * t), ("110100", -sign * t)]

    def ev_post(self, mid, inv_date=None):
        m, rng = self.invs[mid], self.rng
        if m["state"] != "draft":
            return
        mv = self.env["account.move"].browse(mid)
        inv_date = inv_date or self.today
        mv.invoice_date = inv_date
        if self.lock and inv_date <= self.lock:       # closed month: Odoo moves the entry to the first open day
            date = self.lock + dt.timedelta(days=1)
        else:
            date = inv_date
        mv.action_post()
        cur, refund = m["cur"], m["kind"] == "out_refund"
        s = -1 if refund else 1
        net, tax = sum((l["net"] for l in m["lines"]), D(0)), sum((l["tax"] for l in m["lines"]), D(0))
        total = net + tax
        self.check("%s %s net" % (m["kind"], mv.name), net, mv.amount_untaxed)
        self.check("%s %s total" % (m["kind"], mv.name), total, mv.amount_total)
        if mv.date != date or mv.invoice_date != inv_date:
            self.miss.write("%s %s: dates %s/%s, odoo %s/%s\n" % (self.now, mv.name, inv_date, date, mv.invoice_date, mv.date))
        gl = {}
        for l in m["lines"]:
            a = l.get("acct") or ("401000" if l["product"] in SRV else "400000")
            gl[a] = gl.get(a, D(0)) - s * self.usd(l["net"], cur, inv_date)
        if tax:
            # converted line by line when the invoice is made, and as one amount if its date, and so the rate, changes later
            if self.rate(cur, m["made"]) == self.rate(cur, inv_date):
                gl["251000"] = -s * sum((self.usd(l["tax"], cur, inv_date) for l in m["lines"]), D(0))
            else:
                gl["251000"] = -s * self.usd(tax, cur, inv_date)
            self.owe_tax(mid, date, -gl["251000"])
        ar = -sum(gl.values(), D(0))
        gl["121000"] = ar
        self.check("%s %s receivable" % (m["kind"], mv.name), ar,
                   sum(mv.line_ids.filtered(lambda l: l.account_id.id == self.acc["121000"]).mapped("balance")))
        self.book("m-%d" % mid, date, m["kind"], list(gl.items()) + self.cogs(m["lines"], s))
        m.update({"state": "posted", "name": mv.name, "date": date, "inv_date": inv_date, "total": total, "open": total,
                  "open_usd": abs(ar), "total_usd": abs(ar), "first": mid, "net": net})
        self.L("invoice", id=mid, number=mv.name, kind=m["kind"], invoice_date=inv_date, date=date, entered=self.now,
               customer=m["c"]["name"], country=m["c"]["country"], state=m["c"]["state"], team=m["team"], order=m.get("order"),
               currency=cur, net=net, tax=tax, total=total, net_usd=sum((-s * v for a, v in gl.items() if a[0] == "4"), D(0)),
               due=inv_date + dt.timedelta(days=m["c"]["terms"]) if not refund else inv_date, of=m.get("of"),
               lines=[{k: l.get(k) for k in ("product", "qty", "uom", "f", "price", "disc", "net", "tax")} for l in m["lines"]])
        if refund:
            self.after_refund(mid)
            return
        c = m["c"]
        x = rng.random()
        if m["team"] == "Online Store":
            self.at(self.today, "pay", min(23.5, self.now.hour + .5), mid=mid, share=1)
        elif x < .015:
            self.after(rng.randint(0, 4), "void_invoice", mid=mid)
        elif x < .955:
            due = inv_date + dt.timedelta(days=c["terms"] + c["late"] + rng.choice([-2, 0, 0, 1, 3, 8, 20]))
            due = next_workday(max(due, self.today))
            if rng.random() < .13:
                self.at(due, "pay", mid=mid, share=rng.choice([.3, .4, .5, .6, .7]))
            else:
                self.at(due, "pay", mid=mid, share=1)
        if rng.random() < (.17 if m["team"] != "Online Store" else .08):
            self.after(rng.randint(3, 38), "credit", mid=mid)

    def ev_void_invoice(self, mid):
        """Posted with a wrong customer reference: reset to draft, cancelled, made again."""
        m = self.invs[mid]
        if m["state"] != "posted" or m["open"] != m["total"] or self.lock and m["date"] <= self.lock:
            return
        mv = self.env["account.move"].browse(mid)
        mv.button_draft()
        mv.button_cancel()
        self.void(m)
        self.L("entry_void", key="m-%d" % mid)
        self.L("invoice_state", id=mid, state="cancel", was="posted", at=self.now)
        self.pos.get("tax", {}).pop(mid, None)
        self.count("invoices cancelled")
        self.after(1, "invoice", oid=m["oid"])

    # ---- payments ----------------------------------------------------------------------------------------
    def ev_pay(self, mid, share=1):
        m, rng = self.invs[mid], self.rng
        if m["state"] != "posted" or m["open"] <= 0:
            return
        amt = m["open"] if share == 1 else money(m["open"] * D(share))
        self.pay(mid, amt)
        if m["open"] > 0 and rng.random() < .8:
            self.after(rng.randint(10, 60), "pay", mid=mid, share=1)

    def pay(self, mid, amt):
        """Register a payment on an invoice, bill or credit note, and expect it at the bank a few days later."""
        m, rng = self.invs[mid], self.rng
        out = m["kind"] in ("in_invoice", "out_refund")
        supplier = m["kind"].startswith("in_")
        cur = m["cur"]
        bank = "MER" if m["team"] in ("Online Store", "Showroom") else ("CAD" if cur == "CAD" else "CHK")
        mv = self.env["account.move"].browse(mid)
        self.check("open amount %s" % mv.name, m["open"], mv.amount_residual)
        w = self.env["account.payment.register"].with_context(active_model="account.move", active_ids=[mid]).create({
            "payment_date": self.today, "journal_id": self.r["bank"][bank], "amount": float(amt),
            "currency_id": self.r[cur], "payment_difference_handling": "open"})
        p = w._create_payments()
        usd = self.usd(amt, cur, self.today)
        s = -1 if out else 1
        ctl = "211000" if supplier else "121000"
        o_acct = "101404" if out else "101403"
        self.pay_no += 1
        self.book("m-%d" % p.move_id.id, self.today, "payment", [(o_acct, s * usd), (ctl, -s * usd)])
        self.L("payment", no=self.pay_no, name=p.name, date=self.today, direction="out" if out else "in", currency=cur, amount=amt,
               usd=usd, document=mid, number=m["name"], customer=m["c"]["name"], supplier=supplier, bank=bank)
        self.count("payments out" if out else "payments in")
        self.settle(mid, {"open": amt, "total": amt, "open_usd": usd, "total_usd": usd}, self.today, "p%d" % self.pay_no)
        lag = rng.choice([1, 1, 1, 2]) if bank == "MER" else rng.choice([0, 1, 1, 2, 3, 4])
        d = next_workday(self.today + dt.timedelta(days=lag))
        kw = {"partner": m["c"]["id"], "clear": (p.move_id.id, s * usd)}
        bcur = self.r["bank_cur"][bank]
        amount = s * amt
        if bcur != cur:                            # euros paid from a dollar account, at the bank's rate that day
            kw["foreign"] = (cur, s * amt)
            amount = s * money(D(amt) / self.rate(cur, d if d <= self.today else self.today) * D("1.004"))
        self.expect_bank(bank, d, amount, "%s %s" % ("Payment" if out else "Receipt", m["name"]), o_acct, **kw)

    def settle(self, mid, other, d, key):
        """Set a payment or credit note against a document."""
        m = self.invs[mid]
        debit = m["kind"] in ("out_invoice", "in_refund")      # the document's side of the control account
        acct = "211000" if m["kind"].startswith("in_") else "121000"
        take = self.match(acct, m["cur"], m if debit else other, other if debit else m, d, "%s-%s" % (key, mid))
        self.L("settled", document=mid, date=d, amount=take, currency=m["cur"], open=m["open"])
        return take

    # ---- credit notes and returns ---------------------------------------------------------------------------
    def ev_credit(self, mid):
        m, rng = self.invs[mid], self.rng
        if m["state"] != "posted" or m.get("credited"):
            return
        o = self.orders[m["oid"]]
        m["credited"] = True
        goods = [l for l in m["lines"] if l["product"] in PROD]
        ret = rng.random() < .62 and goods
        inv = self.env["account.move"].browse(mid)
        lines = []
        if ret:
            for l in rng.sample(goods, min(len(goods), rng.choice([1, 1, 2]))):
                q = l["qty"] if l["qty"] < 3 or rng.random() < .4 else max(1, l["qty"] // rng.choice([2, 2, 3]))
                src = [(pid, rec[l["sol"]]) for pid, rec in o["picks"] if rec.get(l["sol"], 0) >= q]
                if src:
                    lines.append((l, q, src[-1][0]))
            for pid in sorted({x[2] for x in lines}):
                self.goods_back(o, pid, [(l, q) for l, q, p in lines if p == pid])
        w = self.env["account.move.reversal"].with_context(active_model="account.move", active_ids=[mid]).create({
            "date": self.today, "journal_id": inv.journal_id.id,
            "reason": "Goods returned" if lines else rng.choice(["Damaged in transit", "Price correction", "Late delivery allowance"])})
        cn = self.env["account.move"].browse(w.refund_moves()["res_id"])
        new = []
        if lines:
            keep = {l["sol"]: q for l, q, _ in lines}
            cmds = []
            for al in cn.invoice_line_ids:
                q = keep.get(al.sale_line_ids[:1].id) if al.display_type == "product" else None
                cmds.append(Command.update(al.id, {"quantity": q}) if q else Command.delete(al.id))
            cn.write({"invoice_line_ids": cmds})
            for l, q, _ in lines:
                net = line_net(q, l["price"], l["disc"])
                new.append({**l, "qty": q, "net": net, "tax": line_tax(net, o["taxp"]) if o["taxp"] else D(0)})
                for x in o["lines"]:
                    if x["sol"] == l["sol"]:
                        x["inv"] -= q
                        x["done"] -= q
                        x["qty"] -= q              # not shipped again
        else:
            amt = money(m["net"] * D(rng.choice(["0.05", "0.10", "0.15", "0.25"])))
            cn.write({"invoice_line_ids": [Command.delete(al.id) for al in cn.invoice_line_ids] + [Command.create({
                "name": w.reason, "quantity": 1, "price_unit": float(amt), "account_id": self.acc["400000"],
                "tax_ids": [Command.set([o["tax_id"]] if o["tax_id"] else [])]})]})
            new.append({"product": None, "qty": 1, "uom": "unit", "f": 1, "price": amt, "disc": 0, "net": amt, "acct": "400000",
                        "tax": line_tax(amt, o["taxp"]) if o["taxp"] else D(0), "sol": None})
        self.invs[cn.id] = {"kind": "out_refund", "cur": m["cur"], "lines": new, "oid": m["oid"], "c": m["c"], "state": "draft", "made": self.today,
                            "team": m["team"], "of": mid, "order": m["order"]}
        self.count("credit notes")
        if rng.random() < .93:                     # approved by a second person, sometimes days later
            self.after(rng.choice([0, 0, 1, 2, 4, 7]), "post", mid=cn.id)
        else:
            self.L("draft_invoice", id=cn.id, order=m["order"], at=self.now)

    def goods_back(self, o, pid, items):
        pick = self.env["stock.picking"].browse(pid)
        w = self.env["stock.return.picking"].with_context(active_id=pid, active_ids=[pid], active_model="stock.picking").create({
            "picking_id": pid})
        want = {l["sol"]: q for l, q in items}
        for rl in w.product_return_moves:
            sol = rl.move_id.sale_line_id.id
            l = next((l for l, _ in items if l["sol"] == sol), None)
            per = 1 if l and rl.move_id.product_uom.id == self.r["uom"][l["uom"]] else (l["f"] if l else 1)
            rl.quantity = want.get(sol, 0) * per
        back = self.env["stock.picking"].browse(w.action_create_returns()["res_id"])
        for mv in back.move_ids:
            mv.quantity, mv.picked = mv.product_uom_qty, True
        self.validate(back)
        moves = [self.shift(l["product"], q * l["f"], "CUSTOMER", "SPK") for l, q in items]
        self.L("stock", doc=back.name, reason="customer return", order=o["name"], at=self.now, moves=moves)
        self.count("customer returns")
        if self.rng.random() < .35:
            l, q = items[0]
            self.scrap(l["product"], max(1, min(q * l["f"], self.have("SPK", l["product"])) // 2))

    def scrap(self, code, q):
        if q <= 0 or self.have("SPK", code) < q:
            return
        s = self.env["stock.scrap"].create({"product_id": self.r["prod"][code], "scrap_qty": q, "location_id": self.r["loc"]["SPK"],
                                            "product_uom_id": self.r["uom"][PROD[code][3]]})
        s.action_validate()
        val = money(D(PROD[code][4]) * q)
        self.L("stock", doc=s.name, reason="scrap", at=self.now, moves=[self.shift(code, q, "SPK", "INVENTORY")])
        self.book("scrap-%d" % s.id, self.today, "scrap", [("508000", val), ("110100", -val)])
        self.count("scrap orders")

    def after_refund(self, cid):
        """Set the credit note against its invoice; what is left over is paid back."""
        cn = self.invs[cid]
        m = self.invs[cn["of"]]
        take = min(cn["open"], m["open"])
        if take > 0:
            aid = self.acc["121000"]
            ls = (self.env["account.move"].browse([cid, cn["of"]])).line_ids.filtered(
                lambda l: l.account_id.id == aid and not l.reconciled)
            ls.reconcile()
            self.settle(cn["of"], cn, max(self.today, m["date"]), "c%d" % cid)
            self.L("settled", document=cid, date=self.today, amount=take, currency=cn["cur"], open=cn["open"])
        if cn["open"] > 0 and self.rng.random() < .85:
            self.after(self.rng.choice([1, 2, 5]), "pay", mid=cid, share=1)

    @staticmethod
    def shelf(p):
        """What the showroom likes to have on the shelf."""
        return 2 * (100 if p[3] == "ft" else 6 * p[9] if p[4] < 5 else max(3, p[9]))

    # ---- purchasing ---------------------------------------------------------------------------------------
    def ev_replenish(self):
        rng, d = self.rng, self.today
        need = {}
        for p in C.PRODUCTS:
            code, per = p[0], C.UOMS[p[7]][1]
            ahead = d + dt.timedelta(days=C.SUPPLIERS[p[8]][3] + 14)
            season = C.SNOW_SEASON[ahead.month] if p[2] == 5 else C.SEASON[ahead.month]
            weekly = C.weekly(p) * max(season, .05)
            target = weekly * (C.SUPPLIERS[p[8]][3] / 7 + 7)
            pos = self.have("SPK", code) + self.on_order.get(code, 0)
            if pos < target * .55:
                need.setdefault(p[8], []).append((code, max(1, math.ceil((target - pos) / per))))
            # showroom shelf
            low = self.shelf(p) // 2
            sh = self.have("SHOW", code) + self.have("TRANSIT", code)
            if sh < low and self.have("SPK", code) > low * 2 and (d.year, d.month) != C.SHOWROOM_OFF:
                self.pos.setdefault("move", []).append((code, low * 2))
        for sup in sorted(need):
            self.at(d, "purchase", sup=sup, lines=need[sup])
        if self.pos.get("move"):
            self.at(d, "to_showroom", lines=self.pos.pop("move"))

    def ev_to_showroom(self, lines):
        """Two steps with the company's own van: out of the warehouse, and into the showroom one to three days later."""
        pick, moves = self.transfer("SPK", "TRANSIT", lines)
        self.L("stock", doc=pick.name, reason="to showroom, out", at=self.now, moves=moves)
        self.after(self.rng.choice([1, 1, 2, 3]), "arrive", lines=[(m["product"], m["qty"]) for m in moves])

    def ev_arrive(self, lines):
        pick, moves = self.transfer("TRANSIT", "SHOW", lines)
        self.L("stock", doc=pick.name, reason="to showroom, in", at=self.now, moves=moves)

    def transfer(self, a, b, lines):
        loc = self.r["loc"]
        got = []
        for c, q in lines:                         # typed in by hand, in whole packs where the goods come in packs
            q, f = min(q, self.have(a, c)), C.UOMS[PROD[c][7]][1]
            uom, f = (PROD[c][7], f) if q >= f else (PROD[c][3], 1)
            if q > 0:
                got.append((c, q // f * f, uom, f))
        lines = [(c, q) for c, q, _, _ in got]
        pick = self.env["stock.picking"].create({
            "picking_type_id": self.r["int_type"], "location_id": loc[a], "location_dest_id": loc[b],
            "move_ids": [Command.create({"product_id": self.r["prod"][c], "product_uom_qty": q // f, "location_id": loc[a],
                                         "product_uom": self.r["uom"][uom], "location_dest_id": loc[b]})
                         for c, q, uom, f in got]})
        pick.action_confirm()
        for mv in pick.move_ids:
            mv.quantity, mv.picked = mv.product_uom_qty, True
        self.validate(pick)
        self.count("internal transfers")
        return pick, [self.shift(c, q, a, b) for c, q in lines]

    def ev_purchase(self, sup, lines):
        rng = self.rng
        name, cur, _, lead, terms = C.SUPPLIERS[sup]
        ls = [{"product": c, "qty": q, "uom": PROD[c][7], "f": C.UOMS[PROD[c][7]][1], "price": D(self.sup_price(c)), "done": 0,
               "billed": 0} for c, q in lines]
        po = self.env["purchase.order"].create({
            "partner_id": self.r["supplier"][sup], "currency_id": self.r[cur], "picking_type_id":
            self.env["stock.warehouse"].browse(self.r["wh"]).in_type_id.id,
            "order_line": [Command.create({"product_id": self.r["prod"][x["product"]], "product_qty": x["qty"],
                                           "product_uom_id": self.r["uom"][x["uom"]], "price_unit": float(x["price"]),
                                           "tax_ids": [Command.clear()]}) for x in ls]})
        for x, l in zip(ls, po.order_line):
            x["pol"] = l.id
            x["net"] = line_net(x["qty"], x["price"])
        self.check("purchase %s" % po.name, sum((x["net"] for x in ls), D(0)), po.amount_untaxed)
        self.orders["P%d" % po.id] = {"name": po.name, "id": po.id, "sup": sup, "cur": cur, "lines": ls}
        self.L("purchase", order=po.name, at=self.now, supplier=name, currency=cur, net=sum((x["net"] for x in ls), D(0)),
               lines=[{k: x[k] for k in ("product", "qty", "uom", "f", "price", "net")} for x in ls])
        self.count("purchase orders")
        x = rng.random()
        if x < .05:                                 # asked for a price, never ordered
            if x < .03:
                po.button_cancel()
                self.L("purchase_state", order=po.name, state="cancel", at=self.now)
            return
        for y in ls:
            self.on_order[y["product"]] = self.on_order.get(y["product"], 0) + y["qty"] * y["f"]
        self.after(rng.choice([0, 0, 1, 2]), "po_confirm", key="P%d" % po.id)

    def ev_po_confirm(self, key):
        o, rng = self.orders[key], self.rng
        self.env["purchase.order"].browse(o["id"]).button_confirm()
        self.L("purchase_state", order=o["name"], state="purchase", at=self.now)
        lead = C.SUPPLIERS[o["sup"]][3]
        self.after(max(3, lead + rng.randint(-4, 9)), "receive", key=key)

    def ev_receive(self, key):
        o, rng = self.orders[key], self.rng
        pick = self.env["purchase.order"].browse(o["id"]).picking_ids.filtered(lambda p: p.state not in ("done", "cancel"))[:1]
        want = [x for x in o["lines"] if x["done"] < x["qty"]]
        part = rng.random() < .2
        moves, got = [], []
        for i, x in enumerate(want):
            q = x["qty"] - x["done"]
            if part and q > 1 and i % 2 == 0:
                q = q - max(1, q // 3)
            mv = pick.move_ids.filtered(lambda m: m.purchase_line_id.id == x["pol"] and m.state not in ("done", "cancel"))
            per = 1 if mv.product_uom.id == self.r["uom"][x["uom"]] else x["f"]
            mv.quantity, mv.picked = q * per, True
            x["done"] += q
            self.on_order[x["product"]] -= q * x["f"]
            moves.append(self.shift(x["product"], q * x["f"], "SUPPLIER", "SPK"))
            got.append((x["pol"], q))
        self.validate(pick)
        self.L("stock", doc=pick.name, reason="receipt", order=o["name"], at=self.now, moves=moves)
        self.count("receipts")
        if any(x["done"] < x["qty"] for x in want):
            self.after(rng.randint(6, 18), "receive", key=key)
        self.after(rng.choice([0, 1, 2, 3, 5, 8, 12]), "goods_bill", key=key, got=got, shipped=self.today)

    def ev_goods_bill(self, key, got, shipped):
        o, rng = self.orders[key], self.rng
        up = D(1)
        if rng.random() < .1:
            up = D(rng.choice(["1.02", "1.03", "1.05", "0.98"]))
        lines = []
        for pol, q in got:
            x = next(y for y in o["lines"] if y["pol"] == pol)
            x["billed"] += q
            lines.append((x, q, money(x["price"] * up), None, None))
        inv_date = min(self.today, shipped - dt.timedelta(days=rng.choice([0, 0, 1, 2, 4])))
        self.sup_no += rng.randint(1, 60)
        self.bill(o["sup"], inv_date, o["cur"], lines, "INV%d" % self.sup_no, po=o, draft=rng.random() < .03)

    def bill(self, sup, inv_date, cur, lines, ref, po=None, draft=False, refund=False):
        """A supplier's bill: its own date on it, and the accounting date is the day it is typed in."""
        rng = self.rng
        terms = C.SUPPLIERS[sup][4] if sup in C.SUPPLIERS else 15
        cmds, rec, gl = [], [], {}
        for x, q, price, acct, label in lines:
            net = line_net(q, price)
            if x:
                cmds.append(Command.create({"product_id": self.r["prod"][x["product"]], "quantity": q, "price_unit": float(price),
                                            "product_uom_id": self.r["uom"][x["uom"]], "purchase_line_id": x["pol"],
                                            "tax_ids": [Command.clear()]}))
                rec.append({"product": x["product"], "qty": q, "uom": x["uom"], "f": x["f"], "price": price, "net": net})
            else:
                cmds.append(Command.create({"name": label, "quantity": q, "price_unit": float(price), "account_id": self.acc[acct],
                                            "tax_ids": [Command.clear()]}))
                rec.append({"product": None, "qty": q, "uom": "unit", "f": 1, "price": price, "net": net, "acct": acct})
            a = acct or "110100"
            gl[a] = gl.get(a, D(0)) + self.usd(net, cur, inv_date)
            if x:                                  # goods are kept at standard cost; the rest is a price variance
                now = self.rate(cur, self.today)
                over = D(q) * price - D(q) * x["f"] * D(PROD[x["product"]][4]) * now
                if money(over) != 0:
                    gl["509000"] = gl.get("509000", D(0)) + money(over / now)
                    gl["110100"] -= money(over / now)
        mv = self.env["account.move"].create({
            "move_type": "in_refund" if refund else "in_invoice", "partner_id": self.r["supplier"][sup], "invoice_date": inv_date, "date": self.today,
            "currency_id": self.r[cur], "ref": ref, "invoice_payment_term_id": self.term(terms), "invoice_line_ids": cmds})
        total = sum((l["net"] for l in rec), D(0))
        name = (C.SUPPLIERS[sup][0] if sup in C.SUPPLIERS else sup)
        kind = "in_refund" if refund else "in_invoice"
        m = {"kind": kind, "cur": cur, "lines": rec, "c": {"id": self.r["supplier"][sup], "name": name}, "team": None,
             "state": "draft"}
        self.invs[mv.id] = m
        self.count("supplier credits" if refund else "supplier bills")
        if draft:
            self.L("draft_invoice", id=mv.id, supplier=name, at=self.now, net=total, currency=cur)
            return
        mv.date = self.today
        mv.action_post()
        self.check("bill %s" % mv.name, total, mv.amount_total)
        if mv.date != self.today or mv.invoice_date != inv_date:
            self.miss.write("%s %s: bill dates %s/%s, odoo %s/%s\n" % (self.now, mv.name, inv_date, self.today, mv.invoice_date, mv.date))
        if refund:
            gl = {a: -v for a, v in gl.items()}
        ap = -sum(gl.values(), D(0))
        gl["211000"] = ap
        self.check("bill %s payable" % mv.name, ap, sum(mv.line_ids.filtered(
            lambda l: l.account_id.id == self.acc["211000"]).mapped("balance")))
        self.book("m-%d" % mv.id, self.today, kind, list(gl.items()))
        m.update({"state": "posted", "name": mv.name, "date": self.today, "inv_date": inv_date, "total": total, "open": total,
                  "open_usd": abs(ap), "total_usd": abs(ap), "net": total})
        self.L("bill", id=mv.id, number=mv.name, kind=kind, invoice_date=inv_date, date=self.today, entered=self.now, supplier=name, currency=cur,
               net=total, net_usd=abs(ap), order=po["name"] if po else None, due=inv_date + dt.timedelta(days=terms), lines=rec)
        due = next_workday(max(self.today + dt.timedelta(days=1), inv_date + dt.timedelta(days=terms + rng.choice([-3, -1, 0, 0, 2, 6]))))
        self.at(due, "pay", mid=mv.id, share=1)

    # ---- stock counts ---------------------------------------------------------------------------------------
    def ev_count_stock(self, n):
        rng = self.rng
        moves = []
        for code in rng.sample([p[0] for p in C.PRODUCTS], n):
            loc = "SPK" if rng.random() < .75 else "SHOW"
            q = self.have(loc, code)
            off = rng.choice([0, -1, -1, -2, 1, -3, 2]) * (max(1, q // 60))
            if q + off >= 0:
                self.adjust(code, loc, q + off, "cycle count", moves)
                self.count("stock counts")
        if moves:
            self.L("stock", doc="count", reason="cycle count", at=self.now, moves=moves)

    # ---- showroom ------------------------------------------------------------------------------------------
    def ev_pos_open(self):
        cfg = self.env["pos.config"].browse(self.r["pos"])
        cfg.open_ui()
        s = cfg.current_session_id
        s.set_opening_control(float(self.till), None)
        self.ses = {"id": s.id, "orders": [], "cash": D(0), "card": D(0), "gl": {}, "cost": {}, "moves": [], "back": []}

    def ev_pos_sale(self):
        rng, env = self.rng, self.env
        se = self.ses
        named = rng.random() < .22
        c = rng.choice(self.cust["Showroom"]) if named else None
        lines = []
        for code in self.pick_products("Showroom", rng.choice([1, 1, 1, 2, 2, 3, 4])):
            p = PROD[code]
            q = (rng.choice([10, 20, 30, 50]) if p[3] == "ft" else rng.choice([1, 1, 1, 2]) * (4 if p[4] < 5 else 1))
            q = min(q, self.have("SHOW", code) - sum(m["qty"] for m in se["moves"] if m["product"] == code))
            if q > 0:
                lines.append({"product": code, "qty": q, "price": D(p[5]), "disc": 10 if rng.random() < .08 else 0, "ref": False})
        old = self.pos.setdefault("recent", [])
        if old and rng.random() < .035:             # brought back within a few weeks
            o = old.pop(rng.randrange(len(old)))
            lines = [{**o["line"], "qty": -o["line"]["qty"], "ref": o["pol"]}]
            c = None
        if not lines:
            return
        cents = lambda v: D(str(round(float(v), 2)))
        cmds = []
        for l in lines:
            l["net"] = line_net(l["qty"], l["price"], l["disc"])
            l["tax"] = line_tax(l["net"], C.NV_TAX)
            l["f"], l["uom"] = 1, PROD[l["product"]][3]
            cmds.append(Command.create({
                "product_id": self.r["prod"][l["product"]], "qty": l["qty"], "price_unit": float(l["price"]), "discount": l["disc"],
                "price_subtotal": float(l["net"]), "price_subtotal_incl": float(l["net"] + l["tax"]),
                "tax_ids": [Command.set([self.r["tax"]["NV"]])], "refunded_orderline_id": l["ref"],
                "full_product_name": PROD[l["product"]][1]}))
        net, tax = sum((l["net"] for l in lines), D(0)), sum((l["tax"] for l in lines), D(0))
        total = net + tax
        cash = rng.random() < .27
        invoiced = bool(c) and rng.random() < .12
        uid = "%08x-%04x-%04x" % (rng.getrandbits(32), rng.getrandbits(16), rng.getrandbits(16))
        now = fields.Datetime.now()
        data = {"amount_paid": float(total), "amount_return": 0, "amount_tax": float(tax), "amount_total": float(total),
                "date_order": fields.Datetime.to_string(now), "fiscal_position_id": False, "pricelist_id": self.r["pl"]["USD"],
                "name": "Order %s" % uid, "last_order_preparation_change": "{}", "lines": cmds, "partner_id": c["id"] if c else False,
                "session_id": se["id"], "uuid": uid, "user_id": env.uid, "to_invoice": invoiced, "state": "paid",
                "is_refund": bool(lines[0]["ref"]),
                "payment_ids": [Command.create({"amount": float(total), "name": fields.Datetime.to_string(now),
                                                "payment_method_id": self.r["cashm"] if cash else self.r["card"]})]}
        res = env["pos.order"].with_context(generate_pdf=False).sync_from_ui([data])
        po = env["pos.order"].browse([x["id"] for x in res["pos.order"] if x["uuid"] == uid])
        self.check("pos %s" % po.name, total, po.amount_total)
        self.check("pos %s tax" % po.name, tax, po.amount_tax)
        se["cash" if cash else "card"] += total
        for l in lines:
            se["moves"].append({"product": l["product"], "qty": l["qty"]})
        if not lines[0]["ref"] and len(lines) == 1:
            old.append({"line": dict(lines[0]), "pol": po.lines[:1].id})
            del old[:-25]
        self.L("pos_order", id=po.id, at=self.now, customer=c["name"] if c else None, net=net, tax=tax, total=total,
               paid="cash" if cash else "card", refund=bool(lines[0]["ref"]), invoiced=invoiced,
               lines=[{k: l[k] for k in ("product", "qty", "uom", "f", "price", "disc", "net", "tax")} for l in lines])
        self.count("point-of-sale orders")
        if invoiced:
            mv = po.account_move
            d = self.today
            gl = {"400000": -net, "251000": -tax, "121000": total}
            self.book("m-%d" % mv.id, d, "out_invoice", list(gl.items()) + self.cogs(lines), ref="showroom")
            self.L("invoice", id=mv.id, number=mv.name, kind="out_invoice", invoice_date=mv.invoice_date and d, date=d, entered=self.now,
                   customer=c["name"], country="US", state="NV", team="Showroom", order=None, currency="USD", net=net, tax=tax,
                   total=total, net_usd=net, due=d, pos_order=po.id,
                   lines=[{k: l[k] for k in ("product", "qty", "uom", "f", "price", "disc", "net", "tax")} for l in lines])
            se["back"].append((mv.id, total))
            self.owe_tax(mv.id, d, tax)
            self.count("point-of-sale orders invoiced")
        else:
            for l in lines:
                se["gl"]["400000"] = se["gl"].get("400000", D(0)) - l["net"]
                se["gl"]["251000"] = se["gl"].get("251000", D(0)) - l["tax"]
                se["cost"][l["product"]] = se["cost"].get(l["product"], 0) + l["qty"]

    def ev_pos_close(self):
        rng, se = self.rng, self.ses
        s = self.env["pos.session"].browse(se["id"])
        if not s.order_ids:                          # nobody came; an empty session is closed as it is
            s.close_session_from_ui()
            return
        till = self.till + se["cash"]
        if self.today.weekday() == 5 and till > 300:   # Saturday: takings to the bank
            amt = (till - 150) // 10 * 10
            s.try_cash_in_out("out", float(amt), "Deposit to First Cascade", False, {"translatedType": "out", "formattedAmount": str(amt)})
            st = s.statement_line_ids.sorted("id")[-1:]
            st.move_id.line_ids.filtered(lambda l: l.account_id == st.journal_id.suspense_account_id).account_id = self.acc["101701"]
            self.book("st-%d" % st.id, self.today, "cash", [(self.r["cash_acct"], -amt), ("101701", amt)], ref="deposit")
            self.expect_bank("CHK", next_workday(self.today + dt.timedelta(days=1)), amt, "Cash deposit", "101701")
            till -= amt
        diff = money(rng.choice([-20, -10, -5, -1.5, 2, 5, 10])) if rng.random() < .09 else D(0)
        s.post_closing_cash_details(float(till + diff))
        s.update_closing_control_state_session("")
        res = s.close_session_from_ui()
        if s.state != "closed":
            self.miss.write("%s session %s not closed: %s\n" % (self.now, s.name, res))
        d = self.today
        self.till = till + diff
        gl = dict(se["gl"])
        cost = sum((money(D(PROD[k][4]) * q) for k, q in se["cost"].items()), D(0))
        gl["500000"], gl["110100"] = cost, -cost
        gl["101300"] = se["cash"] + se["card"] - sum((t for _, t in se["back"]), D(0))
        self.book("m-%d" % s.move_id.id, d, "pos session", list(gl.items()), ref=s.name)
        self.owe_tax("s%d" % s.id, d, -se["gl"].get("251000", D(0)))
        if se["back"]:
            t = sum((t for _, t in se["back"]), D(0))
            self.book("posinv-%d" % s.id, d, "pos invoice payments", [("121000", -t), ("101300", t)])
            for mid, t in se["back"]:
                self.L("settled", document=mid, date=d, amount=t, currency="USD", open=D(0))
        if se["cash"]:
            self.book("poscash-%d" % s.id, d, "cash", [(self.r["cash_acct"], se["cash"]), ("101300", -se["cash"])])
        if diff:
            self.book("posdiff-%d" % s.id, d, "cash", [(self.r["cash_acct"], diff), ("442000" if diff > 0 else "702000", -diff)])
        if se["card"]:
            self.book("poscard-%d" % s.id, d, "payment", [("101403" if se["card"] > 0 else "101403", se["card"]), ("101300", -se["card"])])
            pm = s.bank_payment_ids[:1]
            self.expect_bank("MER", next_workday(d + dt.timedelta(days=1)), se["card"], "Card batch %s" % s.name, "101403",
                             clear=(pm.move_id.id, se["card"]))
        agg = {}
        for m in se["moves"]:
            agg[m["product"]] = agg.get(m["product"], 0) + m["qty"]
        moves = [self.shift(k, abs(q), "SHOW" if q > 0 else "CUSTOMER", "CUSTOMER" if q > 0 else "SHOW") for k, q in agg.items() if q]
        self.L("stock", doc=s.name, reason="showroom sales", at=self.now, moves=moves)
        self.L("pos_session", name=s.name, date=d, at=self.now, cash=se["cash"], card=se["card"], difference=diff)
        self.count("point-of-sale sessions")

    # ---- run -------------------------------------------------------------------------------------------
    def param(self, v=None):
        P = self.env0["ir.config_parameter"].sudo()
        if v is None:
            return P.get_param("pilot.day")
        P.set_param("pilot.day", v)

    def commit(self, day):
        st = {k: getattr(self, k) for k in STATE}
        st["ledger"] = self.L.tell()
        with open("%s/state-%s.pkl" % (WORK, day), "wb") as f:
            pickle.dump(st, f)
        self.param(str(day))
        self.env.flush_all()
        self.env.cr.commit()
        if day.weekday() == 6:                     # autovacuum does not wake up under a clock that stands still
            self.env.cr.execute("analyze")
            self.env.cr.commit()
        self.env.invalidate_all()
        old = "%s/state-%s.pkl" % (WORK, day - dt.timedelta(days=2))
        if os.path.exists(old):
            os.remove(old)

    def run(self):
        done = self.param()
        if done:
            with open("%s/state-%s.pkl" % (WORK, done), "rb") as f:
                st = pickle.load(f)
            size = st.pop("ledger")
            for k, v in st.items():
                setattr(self, k, v)
            self.L = Ledger(WORK + "/ledger.jsonl", size)
            day = dt.date.fromisoformat(done) + dt.timedelta(days=1)
            print("resuming after", done, flush=True)
        else:
            import odoo_setup
            self.L = Ledger(WORK + "/ledger.jsonl")
            self.clock(self.now)
            odoo_setup.setup(self)
            day = START
            self.commit(day - dt.timedelta(days=1))
        stop = dt.date.fromisoformat(os.environ["STOP_AFTER"]) if os.environ.get("STOP_AFTER") else END
        while day <= stop:
            self.at(day, "day", .1)
            midnight = dt.datetime.combine(day + dt.timedelta(days=1), dt.time())
            while self.heap and self.heap[0][0] < midnight:
                t, _, kind, kw = heapq.heappop(self.heap)
                self.clock(t)
                getattr(self, "ev_" + kind)(**kw)
            self.commit(day)
            if day.day in (1, 15):
                print(day, self.stats, flush=True)
            day += dt.timedelta(days=1)
        if stop == END:
            self.clock(dt.datetime.combine(END, dt.time(23, 59, 30)))
            print("bank", self.bal, "till", self.till)
            self.L("end", at=self.now, stats=self.stats)
            self.L.tell()
            self.env0["ir.config_parameter"].sudo().search([("key", "=", "pilot.day")]).unlink()
            self.env.cr.commit()
            print("done", self.stats, flush=True)


def main(env):
    logging.getLogger("odoo").setLevel(logging.ERROR)
    Gen(env).run()
