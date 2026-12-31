\pset format unaligned
\pset tuples_only on
select 'booked', (select round(sum(sales_usd),2) from order_sales_lines), (select round(sum(amount_untaxed/currency_rate),2) from sale_order where state='sale');
select 'invoiced', (select round(sum(sales_usd),2) from invoiced_sales_lines), (select sum(amount_untaxed_signed) from account_move where state='posted' and move_type in('out_invoice','out_refund')), (select sum(net_usd) from customer_invoices);
select 'till', (select sum(sales_usd) from showroom_sales_lines), (select sum(amount_total-amount_tax) from pos_order where state in('paid','done'));
select 'revenue', (select sum(amount_usd) from ledger_lines where section='revenue'), (select -sum(l.balance) from account_move_line l join account_account a on a.id=l.account_id where parent_state='posted' and account_type='income');
select 'net income', (select sum(profit_usd) from ledger_lines), (select -sum(l.balance) from account_move_line l join account_account a on a.id=l.account_id where parent_state='posted' and (account_type like 'income%' or account_type like 'expense%'));
select 'balance sheet', (select sum(case section when 'asset' then amount_usd else -amount_usd end) from ledger_lines where section in('asset','liability','equity')) - (select sum(profit_usd) from ledger_lines);
select 'stock: changes, today, quants', (select sum(units) from stock_changes), (select sum(units_on_hand) from stock_on_hand_today), (select sum(quantity) from stock_quant q join stock_location l on l.id=q.location_id where usage in('internal','transit'));
select 'stock differs per product and site', count(*) from (select product_id,site,sum(units) u from stock_changes group by 1,2) a full join stock_on_hand_today b using(product_id,site) where coalesce(a.u,0)<>coalesce(b.units_on_hand,0);
select 'till units, moves', (select sum(units) from showroom_sales_lines where kind='goods'), (select -sum(units) from stock_changes where reason in('showroom sale','showroom return'));
select 'supplier open', (select sum(open_usd) from supplier_bills), (select sum(amount_usd) from ledger_lines where balance_kind='payable');
select 'customer open', (select sum(open_usd) from customer_invoices), (select sum(amount_usd) from ledger_lines where balance_kind='receivable');
select 'goods suppliers', count(distinct supplier_name) filter(where supplies_goods), count(distinct supplier_name) from supplier_bills;
select 'purchases', (select round(sum(cost_usd),2) from purchase_lines), (select round(sum(amount_untaxed/currency_rate),2) from purchase_order where state='purchase');
select 'null units', (select count(*) from order_sales_lines where units_ordered is null), (select count(*) from purchase_lines where units_ordered is null);
select 'reasons', reason, count(*), sum(units) from stock_changes group by 2 order by 2;
select 'keys', (select count(*)-count(distinct line_id) from order_sales_lines),(select count(*)-count(distinct line_id) from invoiced_sales_lines),(select count(*)-count(distinct line_id) from ledger_lines),(select count(*)-count(distinct(move_line_id,site)) from stock_changes),(select count(*)-count(distinct line_id) from purchase_lines),(select count(*)-count(distinct invoice_id) from customer_invoices);
