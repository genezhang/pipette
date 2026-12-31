-- Business concepts as views, for the trial in CONCEPTS.md. Written from the definitions page and the facts of FACTS.md, not for single questions.
create view order_sales_lines as
select l.id as line_id, o.id as order_id, o.name as order_number, (o.date_order at time zone 'UTC' at time zone 'America/Los_Angeles')::date as order_day, ct.name->>'en_US' as channel,
  p.commercial_partner_id as customer_id, cp.name as customer_name, o.user_id as salesperson_id, l.product_id, t.name->>'en_US' as product_name, c.complete_name as category, case when t.type = 'service' then 'service' else 'goods' end as kind,
  l.product_uom_qty * lu.factor / pu.factor as units_ordered, l.qty_delivered * lu.factor / pu.factor as units_kept, pu.name->>'en_US' as unit, l.price_subtotal / o.currency_rate as sales_usd
from sale_order_line l join sale_order o on o.id = l.order_id join res_partner p on p.id = o.partner_id join res_partner cp on cp.id = p.commercial_partner_id left join crm_team ct on ct.id = o.team_id
  left join product_product pp on pp.id = l.product_id left join product_template t on t.id = pp.product_tmpl_id left join product_category c on c.id = t.categ_id left join uom_uom lu on lu.id = l.product_uom_id left join uom_uom pu on pu.id = t.uom_id
where o.state = 'sale' and l.display_type is null;

create view invoiced_sales_lines as
select l.id as line_id, m.id as invoice_id, m.name as invoice_number, m.move_type = 'out_refund' as is_credit_note, m.invoice_date as invoice_day, m.date as accounting_day, ct.name->>'en_US' as channel,
  m.commercial_partner_id as customer_id, cp.name as customer_name, l.product_id, coalesce(t.name->>'en_US', '(no product)') as product_name, coalesce(c.complete_name, '(no product)') as category, case when t.type = 'service' then 'service' when t.id is not null then 'goods' else 'no product' end as kind,
  case when m.move_type = 'out_refund' then -1 else 1 end * l.quantity * coalesce(lu.factor / pu.factor, 1) as units, pu.name->>'en_US' as unit, -l.balance as sales_usd
from account_move_line l join account_move m on m.id = l.move_id join res_partner cp on cp.id = m.commercial_partner_id left join crm_team ct on ct.id = m.team_id
  left join product_product pp on pp.id = l.product_id left join product_template t on t.id = pp.product_tmpl_id left join product_category c on c.id = t.categ_id left join uom_uom lu on lu.id = l.product_uom_id left join uom_uom pu on pu.id = t.uom_id
where m.state = 'posted' and m.move_type in ('out_invoice', 'out_refund') and l.display_type = 'product';

create view showroom_sales_lines as
select l.id as line_id, o.id as till_order_id, o.name as till_order_number, (o.date_order at time zone 'UTC' at time zone 'America/Los_Angeles')::date as sale_day, coalesce(o.is_refund, false) as is_return, o.account_move is not null as has_invoice,
  l.product_id, t.name->>'en_US' as product_name, c.complete_name as category, case when t.type = 'service' then 'service' else 'goods' end as kind, l.qty as units, pu.name->>'en_US' as unit, l.price_subtotal as sales_usd
from pos_order_line l join pos_order o on o.id = l.order_id join product_product pp on pp.id = l.product_id join product_template t on t.id = pp.product_tmpl_id left join product_category c on c.id = t.categ_id left join uom_uom pu on pu.id = t.uom_id
where o.state in ('paid', 'done');

create view ledger_lines as
select l.id as line_id, l.move_id as entry_id, m.name as entry_number, l.date as accounting_day, a.id as account_id, a.code_store->>'1' as account_code, a.name->>'en_US' as account_name,
  case when a.account_type = 'income' then 'revenue' when a.account_type = 'income_other' then 'other income' when a.account_type = 'expense_direct_cost' then 'cost of sales' when a.account_type in ('expense', 'expense_depreciation') then 'operating expense'
    when a.account_type = 'expense_other' then 'other expense' when a.account_type like 'asset%' then 'asset' when a.account_type like 'liability%' then 'liability' when a.account_type like 'equity%' then 'equity' end as section,
  case a.account_type when 'asset_cash' then 'cash' when 'asset_receivable' then 'receivable' when 'liability_payable' then 'payable' else 'other' end as balance_kind,
  case when a.account_type like 'asset%' or a.account_type like 'expense%' then l.balance else -l.balance end as amount_usd,
  case when a.account_type like 'income%' or a.account_type like 'expense%' then -l.balance else 0 end as profit_usd,
  p.commercial_partner_id as partner_id, cp.name as partner_name, l.product_id
from account_move_line l join account_move m on m.id = l.move_id join account_account a on a.id = l.account_id left join res_partner p on p.id = l.partner_id left join res_partner cp on cp.id = p.commercial_partner_id
where l.parent_state = 'posted' and a.account_type <> 'off_balance';

create view stock_changes as
with x as (
  select l.*, m.scrap_id, m.sale_line_id, a.usage as from_usage, b.usage as to_usage, (l.date at time zone 'UTC' at time zone 'America/Los_Angeles')::date as day, a.complete_name as from_name, b.complete_name as to_name
  from stock_move_line l join stock_move m on m.id = l.move_id join stock_location a on a.id = l.location_id join stock_location b on b.id = l.location_dest_id where l.state = 'done')
select x.id as move_line_id, s.site, x.day, x.product_id, t.name->>'en_US' as product_name, c.complete_name as category,
  case when from_usage = 'supplier' then 'received from supplier' when to_usage = 'supplier' then 'returned to supplier'
    when to_usage = 'customer' and sale_line_id is null then 'showroom sale' when to_usage = 'customer' then 'shipped to customer'
    when from_usage = 'customer' and sale_line_id is null then 'showroom return' when from_usage = 'customer' then 'returned by customer'
    when scrap_id is not null then 'scrapped' when 'inventory' in (from_usage, to_usage) and x.day < date '2025-04-01' then 'opening stock' when 'inventory' in (from_usage, to_usage) then 'count correction' else 'transfer' end as reason,
  s.sign * x.quantity_product_uom as units, pu.name->>'en_US' as unit, x.picking_id as delivery_id, p.commercial_partner_id as partner_id
from x cross join lateral (values (from_usage, from_name, -1), (to_usage, to_name, 1)) as e(usage, place, sign)
  cross join lateral (select case when e.usage = 'transit' then 'in transit' when e.place like 'SHOW%' then 'showroom' else 'distribution center' end as site, e.sign) s
  join product_product pp on pp.id = x.product_id join product_template t on t.id = pp.product_tmpl_id left join product_category c on c.id = t.categ_id left join uom_uom pu on pu.id = t.uom_id
  left join stock_picking k on k.id = x.picking_id left join res_partner p on p.id = k.partner_id
where e.usage in ('internal', 'transit');

create view stock_on_hand_today as
select pp.id as product_id, s.site, t.name->>'en_US' as product_name, pp.default_code as product_code, c.complete_name as category, pu.name->>'en_US' as unit, coalesce(q.on_hand, 0) as units_on_hand, coalesce(q.reserved, 0) as units_reserved,
  coalesce(q.on_hand, 0) - coalesce(q.reserved, 0) as units_free, coalesce(q.on_hand, 0) * coalesce((pp.standard_price->>'1')::numeric, 0) as value_usd
from product_product pp join product_template t on t.id = pp.product_tmpl_id left join product_category c on c.id = t.categ_id left join uom_uom pu on pu.id = t.uom_id
  cross join (values ('distribution center'), ('showroom'), ('in transit')) s(site)
  left join (select q.product_id, case when l.usage = 'transit' then 'in transit' when l.complete_name like 'SHOW%' then 'showroom' else 'distribution center' end as site, sum(q.quantity) as on_hand, sum(q.reserved_quantity) as reserved
    from stock_quant q join stock_location l on l.id = q.location_id where l.usage in ('internal', 'transit') group by 1, 2) q on q.product_id = pp.id and q.site = s.site
where t.is_storable;

create view customer_invoices as
select m.id as invoice_id, m.name as invoice_number, m.move_type = 'out_refund' as is_credit_note, m.invoice_date as invoice_day, m.date as accounting_day, m.invoice_date_due as due_day, ct.name->>'en_US' as channel,
  m.commercial_partner_id as customer_id, cp.name as customer_name, m.amount_untaxed_signed as net_usd, m.amount_total_signed as total_usd, m.amount_residual_signed as open_usd,
  case when m.move_type = 'out_invoice' and m.amount_residual_signed > 0 and m.invoice_date_due < date '2026-05-31' then date '2026-05-31' - m.invoice_date_due else 0 end as days_overdue
from account_move m join res_partner cp on cp.id = m.commercial_partner_id left join crm_team ct on ct.id = m.team_id where m.state = 'posted' and m.move_type in ('out_invoice', 'out_refund');

create view supplier_bills as
select m.id as bill_id, m.name as bill_number, m.move_type = 'in_refund' as is_credit_note, m.invoice_date as bill_day, m.date as accounting_day, m.invoice_date_due as due_day, m.commercial_partner_id as supplier_id, cp.name as supplier_name,
  exists (select 1 from purchase_order o join res_partner q on q.id = o.partner_id where o.state = 'purchase' and q.commercial_partner_id = m.commercial_partner_id) as supplies_goods,
  -m.amount_untaxed_signed as net_usd, -m.amount_total_signed as total_usd, -m.amount_residual_signed as open_usd,
  case when m.move_type = 'in_invoice' and m.amount_residual_signed < 0 and m.invoice_date_due < date '2026-05-31' then date '2026-05-31' - m.invoice_date_due else 0 end as days_overdue
from account_move m join res_partner cp on cp.id = m.commercial_partner_id where m.state = 'posted' and m.move_type in ('in_invoice', 'in_refund');

create view purchase_lines as
select l.id as line_id, o.id as purchase_order_id, o.name as purchase_order_number, (o.date_approve at time zone 'UTC' at time zone 'America/Los_Angeles')::date as order_day, p.commercial_partner_id as supplier_id, cp.name as supplier_name,
  l.product_id, t.name->>'en_US' as product_name, c.complete_name as category, case when t.type = 'service' then 'service' else 'goods' end as kind, l.product_qty * lu.factor / pu.factor as units_ordered,
  l.qty_received * lu.factor / pu.factor as units_received, pu.name->>'en_US' as unit, l.price_subtotal / o.currency_rate as cost_usd
from purchase_order_line l join purchase_order o on o.id = l.order_id join res_partner p on p.id = o.partner_id join res_partner cp on cp.id = p.commercial_partner_id left join product_product pp on pp.id = l.product_id
  left join product_template t on t.id = pp.product_tmpl_id left join product_category c on c.id = t.categ_id left join uom_uom lu on lu.id = l.product_uom_id left join uom_uom pu on pu.id = t.uom_id
where o.state = 'purchase' and l.display_type is null;
