#!/usr/bin/env python3
"""Compare the oracle's totals (from the ledger, in Python) with SQL written separately for the same question.

    python3 check.py odoo LEDGER [conn flags]       # e.g. --scratch DIR --port 54337 --dbname pilot_odoo
    python3 check.py subs LEDGER [conn flags]

Prints one line per total and every key that differs; exits non-zero if any does. Nothing is adjusted.
"""
import argparse
import os
import sys
from decimal import Decimal

sys.path.insert(1, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import oracle  # noqa: E402
import pg_scratch  # noqa: E402

PT = "at time zone 'UTC' at time zone 'America/Los_Angeles'"
NY = "at time zone 'America/New_York'"
SALE_MONTH = "to_char(o.date_order %s, 'YYYY-MM')" % PT
GL = ("account_move_line l join account_account a on a.id = l.account_id "
      "join account_move m on m.id = l.move_id and m.state = 'posted'")
INV = "account_move m join res_currency c on c.id = m.currency_id"
POSTED_SALES = "m.state = 'posted' and m.move_type in ('out_invoice', 'out_refund')"
MOVED = """stock_move_line ml join product_product p on p.id = ml.product_id
  join stock_location f on f.id = ml.location_id join stock_location t on t.id = ml.location_dest_id where ml.state = 'done'"""
SIGN = "case when m.move_type = 'out_refund' then -1 else 1 end"
CODE = "(a.code_store->>'1')"
BANK = "case j.code when 'CADB' then 'CAD' else j.code end"


def open_on(d):
    return """
      select c.name, sum(l.amount_currency
          - coalesce((select sum(p.debit_amount_currency) from account_partial_reconcile p where p.debit_move_id = l.id and p.max_date <= '%s'), 0)
          + coalesce((select sum(p.credit_amount_currency) from account_partial_reconcile p where p.credit_move_id = l.id and p.max_date <= '%s'), 0))
      from account_move_line l join account_move m on m.id = l.move_id join account_account a on a.id = l.account_id
      join res_currency c on c.id = m.currency_id
      where %s and a.account_type = 'asset_receivable' and m.date <= '%s' group by 1""" % (d, d, POSTED_SALES, d)


def last_statement(d):
    return """select distinct on (j.id) %s, s.balance_end_real from account_bank_statement s
      join account_journal j on j.id = s.journal_id where s.date <= '%s' order by j.id, s.date desc""" % (BANK, d)


ODOO = {
    "orders_confirmed_count_by_month": "select %s, count(*) from sale_order o where state = 'sale' group by 1" % SALE_MONTH,
    "ordered_net_by_currency_and_month": """select c.name || ' ' || %s, sum(o.amount_untaxed) from sale_order o
        join res_currency c on c.id = o.currency_id where o.state = 'sale' group by 1""" % SALE_MONTH,
    "ordered_net_by_team_fiscal_2026": """select t.name->>'en_US', sum(ol.price_subtotal) from sale_order_line ol
        join sale_order o on o.id = ol.order_id join crm_team t on t.id = o.team_id
        where o.state = 'sale' and (o.date_order %s)::date between '2025-05-01' and '2026-04-30' group by 1""" % PT,
    "orders_by_status": "select state, count(*) from sale_order group by 1",
    "ordered_quantity_in_stock_units_by_product": """select p.default_code, round(sum(ol.product_uom_qty * u.factor / pu.factor), 4)
        from sale_order_line ol join sale_order o on o.id = ol.order_id join product_product p on p.id = ol.product_id
        join product_template pt on pt.id = p.product_tmpl_id join uom_uom u on u.id = ol.product_uom_id
        join uom_uom pu on pu.id = pt.uom_id where o.state = 'sale' and pt.type = 'consu' group by 1""",
    "invoiced_net_of_credits_usd_by_invoice_month": """select to_char(m.invoice_date, 'YYYY-MM'), sum(m.amount_untaxed_signed)
        from account_move m where %s group by 1""" % POSTED_SALES,
    "invoiced_net_of_credits_by_currency_and_accounting_month": """select c.name || ' ' || to_char(m.date, 'YYYY-MM'),
        sum(m.amount_untaxed * %s) from %s where %s group by 1""" % (SIGN, INV, POSTED_SALES),
    "credit_notes_usd_by_team": """select t.name->>'en_US', -sum(l.balance) * -1 from account_move_line l
        join account_move m on m.id = l.move_id join crm_team t on t.id = m.team_id
        where m.state = 'posted' and m.move_type = 'out_refund' and l.display_type = 'product' group by 1""",
    "showroom_net_by_month": """select to_char(o.date_order %s, 'YYYY-MM'), sum(l.price_subtotal) from pos_order_line l
        join pos_order o on o.id = l.order_id where o.state <> 'cancel' group by 1""" % PT,
    "showroom_takings_by_method": """select lower(pm.name->>'en_US'), sum(p.amount) from pos_payment p
        join pos_payment_method pm on pm.id = p.payment_method_id group by 1""",
    "trial_balance": "select %s, sum(l.balance) from %s group by 1 having sum(l.balance) <> 0" % (CODE, GL),
    "posted_income_by_month": """select to_char(l.date, 'YYYY-MM'), -sum(l.balance) from %s
        where a.account_type = 'income' group by 1""" % GL,
    "posted_other_income_by_month": """select to_char(l.date, 'YYYY-MM'), -sum(l.balance) from %s
        where a.account_type = 'income_other' group by 1""" % GL,
    "net_income_fiscal_2026": """select 'net income', -sum(l.balance) from %s where a.account_type ~ '^(income|expense)'
        and l.date between '2025-05-01' and '2026-04-30'""" % GL,
    "expenses_by_account_fiscal_2026": """select %s, sum(l.debit - l.credit) from %s where a.account_type like 'expense%%'
        and l.date between '2025-05-01' and '2026-04-30' group by 1 having sum(l.balance) <> 0""" % (CODE, GL),
    "cost_of_goods_sold_by_month": """select to_char(l.date, 'YYYY-MM'), sum(l.balance) from %s
        where a.name->>'en_US' = 'Cost of Goods Sold' group by 1""" % GL,
    "direct_income_entries_fiscal_2026": """select 'direct', -sum(l.balance) from %s join account_journal j on j.id = m.journal_id
        where j.code = 'MISC' and a.account_type = 'income' and l.date between '2025-05-01' and '2026-04-30'""" % GL,
    "unposted_income_entries": """select m.state, -sum(l.balance) from account_move_line l join account_move m on m.id = l.move_id
        join account_account a on a.id = l.account_id where m.move_type = 'entry' and m.state <> 'posted'
        and a.account_type like 'income%' group by 1""",
    "exchange_gain_less_loss_by_month": """select to_char(l.date, 'YYYY-MM'), -sum(l.balance) from %s
        join account_journal j on j.id = m.journal_id where j.code = 'EXCH' and a.name->>'en_US' like 'Foreign Exchange%%'
        group by 1 having sum(l.balance) <> 0""" % GL,
    "receivable_now_by_currency": "select c.name, sum(m.amount_residual * %s) from %s where %s group by 1" % (SIGN, INV, POSTED_SALES),
    "receivable_on_2025_12_31_by_currency": open_on("2025-12-31"),
    "overdue_invoices_now_by_customer": """select p2.name, sum(m.amount_residual) from %s
        join res_partner p on p.id = m.partner_id join res_partner p2 on p2.id = p.commercial_partner_id
        where m.state = 'posted' and m.move_type = 'out_invoice' and c.name = 'USD' and m.amount_residual > 0
        and m.invoice_date_due < '2026-05-31' group by 1""" % INV,
    "payable_now_by_currency": """select c.name, sum(m.amount_residual) from %s where m.state = 'posted' and m.move_type = 'in_invoice'
        group by 1 having sum(m.amount_residual) <> 0""" % INV,
    "bills_less_credits_usd_by_supplier": """select p.name, -sum(m.amount_untaxed_signed) from account_move m join res_partner p on p.id = m.partner_id
        where m.state = 'posted' and m.move_type in ('in_invoice', 'in_refund') group by 1""",
    "payments_received_by_currency_and_month": """select c.name || ' ' || to_char(p.date, 'YYYY-MM'), sum(p.amount) from account_payment p
        join res_currency c on c.id = p.currency_id where p.payment_type = 'inbound' and p.partner_type = 'customer'
        and p.pos_session_id is null and p.state in ('in_process', 'paid') group by 1""",
    "last_statement_balance_by_2025_09_30": last_statement("2025-09-30"),
    "last_statement_balance_by_2026_04_30": last_statement("2026-04-30"),
    "bank_transactions_up_to_each_date": """select %s || ' ' || d.d, sum(st.amount) from account_bank_statement_line st
        join account_move m on m.id = st.move_id join account_journal j on j.id = m.journal_id and j.type = 'bank'
        join (values ('2025-09-30'), ('2025-12-31'), ('2026-04-30')) d(d) on m.date <= d.d::date
        where m.state = 'posted' group by 1""" % BANK,
    "stock_on_hand_now": """select p.default_code, sum(q.quantity) from stock_quant q join stock_location l on l.id = q.location_id
        join product_product p on p.id = q.product_id where l.usage in ('internal', 'transit') group by 1 having sum(q.quantity) <> 0""",
    "stock_on_hand_end_of_2025_12_31": """select p.default_code, sum(ml.quantity_product_uom *
        ((t.usage in ('internal', 'transit'))::int - (f.usage in ('internal', 'transit'))::int)) from %s
        and (ml.date %s)::date <= '2025-12-31' group by 1""" % (MOVED, PT),
    "stock_in_showroom_now": """select p.default_code, sum(q.quantity) from stock_quant q join stock_location l on l.id = q.location_id
        join product_product p on p.id = q.product_id join stock_warehouse w on w.lot_stock_id = l.id
        where w.name = 'Showroom' group by 1 having sum(q.quantity) <> 0""",
    "net_shipped_to_customers_by_product_fiscal_2026": """select p.default_code,
        sum(ml.quantity_product_uom * ((t.usage = 'customer')::int - (f.usage = 'customer')::int)) from %s
        and (ml.date %s)::date between '2025-05-01' and '2026-04-30' and 'customer' in (t.usage, f.usage) group by 1""" % (MOVED, PT),
    "count_corrections_by_product": """select p.default_code, sum(ml.quantity_product_uom * (case when f.usage = 'inventory' then 1 else -1 end))
        from %s and 'inventory' in (f.usage, t.usage)
        and ml.move_id not in (select id from stock_move where scrap_id is not null) and ml.date >= '2025-04-01'
        group by 1 having sum(ml.quantity_product_uom * (case when f.usage = 'inventory' then 1 else -1 end)) <> 0""" % MOVED,
    "units_received_by_product": """select p.default_code, sum(sm.product_qty) from stock_move sm join product_product p on p.id = sm.product_id
        join stock_location f on f.id = sm.location_id where sm.state = 'done' and f.usage = 'supplier' group by 1""",
    "purchases_ordered_by_currency": """select c.name, sum(o.amount_untaxed) from purchase_order o join res_currency c on c.id = o.currency_id
        where o.state = 'purchase' group by 1""",
}

MONTHS = "generate_series(date '2024-08-01', date '2026-06-01', interval '1 month') g(m)"
ISSUED = "i.status in ('open', 'paid', 'uncollectible')"
USD = "case i.currency when 'USD' then 1 else r.usd_per_unit end"
RATE = "left join exchange_rates r on r.currency = i.currency and r.month = date_trunc('month', i.issued_on)::date"
SUBS = {
    "paid_subscriptions_at_month_end": """select (g.m::date - 1)::text, count(*) from subscriptions s join %s
        on s.paid_from <= g.m::date - 1 and coalesce(s.ended_on, 'infinity') > g.m::date - 1 group by 1""" % MONTHS,
    "customers_by_region_on_2025_12_31": """select region, count(distinct customer_id) from customer_versions
        where daterange(valid_from, valid_to) @> date '2025-12-31' group by 1""",
    "seats_by_plan_on_2026_05_31": """select plan_id::text, sum(seats) from customer_versions
        where daterange(valid_from, valid_to) @> date '2026-05-31' group by 1""",
    "invoiced_before_tax_usd_by_month": """select to_char(i.issued_on, 'YYYY-MM'), round(sum(i.subtotal * %s), 2) from invoices i %s
        where %s group by 1""" % (USD, RATE, ISSUED),
    "invoiced_before_tax_usd_by_region_at_the_time": """select v.region, round(sum(i.subtotal * %s), 2) from invoices i %s
        join customer_versions v on v.customer_id = i.customer_id and daterange(v.valid_from, v.valid_to) @> i.issued_on
        where %s group by 1""" % (USD, RATE, ISSUED),
    "credited_before_tax_by_currency": """select i.currency, sum(n.amount) from credit_notes n join invoices i using (invoice_id) group by 1""",
    "cash_received_by_currency_and_month": """select i.currency || ' ' || to_char(p.attempted_at %s, 'YYYY-MM'), sum(p.amount)
        from payments p join invoices i using (invoice_id) where p.status = 'succeeded' group by 1""" % NY,
    "failed_charges_by_month": "select to_char(attempted_at %s, 'YYYY-MM'), count(*) from payments where status = 'failed' group by 1" % NY,
    "credits_used_by_month": "select to_char(occurred_at %s, 'YYYY-MM'), sum(credits_used) from usage_events group by 1" % NY,
    "credits_left_on_2025_12_31": "select 'credits', sum(balance) from credit_balances where as_of = '2025-12-31'",
    "balance_rows_missing_between_first_and_last": """select 'rows', sum((last - first + 1) - n) from (select customer_id, count(*) n, min(d) as first, max(d) as last
        from (select customer_id, as_of d from credit_balances) x group by 1) y""",
    "standing_cancellation_requests_by_month": """select to_char(requested_at %s, 'YYYY-MM'), count(*) from cancellations
        where withdrawn_at is null group by 1""" % NY,
    "unpaid_open_invoices_by_currency": """select i.currency, sum(i.total - coalesce((select sum(p.amount) from payments p
        where p.invoice_id = i.invoice_id and p.status = 'succeeded'), 0)) from invoices i where i.status = 'open' group by 1""",
    "new_paid_subscriptions_by_month": "select to_char(paid_from, 'YYYY-MM'), count(*) from subscriptions where paid_from is not null group by 1",
    "subscriptions_by_status": "select status, count(*) from subscriptions group by 1",
}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("which", choices=["odoo", "subs"])
    ap.add_argument("ledger")
    pg_scratch.add_conn_args(ap)
    a = ap.parse_args()
    env = pg_scratch.conn_env(a)
    data, reg = oracle.load(a.which, a.ledger)
    sqls = ODOO if a.which == "odoo" else SUBS
    assert set(sqls) == set(reg), set(sqls) ^ set(reg)
    bad = 0
    for name, f in reg.items():
        ours = {k: Decimal(v) for k, v in f(data).items()}
        try:
            out = pg_scratch.psql(env, sqls[name]).stdout
        except RuntimeError as e:
            print("ERROR  %s: %s" % (name, e))
            bad += 1
            continue
        theirs = {k: Decimal(v) for k, v in (line.rsplit("|", 1) for line in out.splitlines()) if v and Decimal(v) != 0}
        diff = [k for k in sorted(set(ours) | set(theirs)) if ours.get(k, 0) != theirs.get(k, 0)]
        bad += bool(diff)
        print("%s %-58s %3d values, sum %14s" % ("DIFFER" if diff else "agree ", name, len(ours), sum(ours.values())))
        for k in diff[:8]:
            print("        %-32s ledger %14s   database %14s" % (k, ours.get(k, 0), theirs.get(k, 0)))
    print("%d of %d totals agree" % (len(reg) - bad, len(reg)))
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
