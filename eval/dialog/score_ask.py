"""What the earlier steps ask for. DROP: columns both writers showed though nobody asked. ASK: what a step newly asks for, beside what each row is
about; an answer with only these leaves out columns the person has already seen. Fixed before the run."""
DROP={'subscriptions-14/1':['customer_id'],'sales-39/1':['unit'],'sales-39/3':['unit'],'time-21/1':['invoice_date'],'time-04/1':['total_usd','invoice_date'],'time-04/2':['total_usd','invoice_date'],
 'subscriptions-14/3':['customers'],'sales-25/2':['quotations_and_orders'],'sales-05/2':['average_monthly_share_pct']}
ASK={k:v.split() for k,v in {'subscriptions-06/2':'month translation_credits','subscriptions-06/3':'month ai_answer_running_total translation_running_total','subscriptions-06/4':'month running_total_abs_difference',
 'sales-30/2':'sales_channel cost_of_goods_usd gross_profit_usd','subscriptions-25/2':'name','subscriptions-25/3':'name avg_balance_dec_2025 growth_pct','subscriptions-25/4':'name','sales-13/2':'shop avg_monthly_invoiced_usd',
 'accounting-02/2':'customer payments','accounting-02/3':'customer share_percent','accounting-02/4':'customer share_percent','sales-17/2':'shop invoices invoice_value_before_tax_usd','inventory-09/2':'product_category stock_value_usd',
 'inventory-08/2':'product difference_from_average_usd','inventory-08/3':'product pct_of_largest','subscriptions-09/2':'month last_balance_year_earlier','subscriptions-09/3':'month change_credits change_pct','accounting-12/2':'account share_pct',
 'sales-06/2':'product shops orders','sales-06/3':'product amount_rank shops_rank orders_rank','subscriptions-04/3':'reason amount_before_tax_usd',
 'accounting-01/2':'account month previous_month_expense_usd change_usd','accounting-01/3':'account month','sales-11/2':'product','sales-11/3':'product wholesale_west_usd wholesale_east_usd canada_usd online_store_usd',
 'accounting-17/2':'account_name','accounting-17/3':'account_name expense_feb_2026_usd','sales-04/2':'month open_days','sales-04/3':'month sales_per_open_day','sales-39/3':'product revenue_per_dollar_of_cost',
 'sales-24/2':'month average_ordered_per_shop_usd','sales-24/3':'month','subscriptions-08/2':'country failed_share_pct_jul2025_may2026','subscriptions-08/3':'country change_pct_points','sales-33/2':'salesperson expected_revenue_lost'}.items()}
