"""Master data for the invented company, entered through Odoo's ORM. Called once by odoo_generate.main()."""
import datetime as dt

import odoo_catalog as C
from ledger import D
from odoo import Command


def setup(g):
    env = g.env
    co = env.company
    admin = env.ref("base.user_admin")
    admin.write({"name": "Office Admin", "tz": C.TZ, "email": "office@tamarack-trail.example",
                 "group_ids": [Command.link(env.ref(x).id) for x in (
                     "account.group_account_manager", "account.group_account_user", "stock.group_stock_manager",
                     "purchase.group_purchase_manager", "sales_team.group_sale_manager",
                     "point_of_sale.group_pos_manager", "stock.group_stock_multi_locations",
                     "stock.group_stock_multi_warehouses", "uom.group_uom", "base.group_multi_currency")]})
    co.write({"fiscalyear_last_day": C.FY_END_DAY, "fiscalyear_last_month": str(C.FY_END_MONTH),
              "account_opening_date": dt.date(2025, 4, 1), "tax_calculation_rounding_method": "round_per_line"})
    co.partner_id.tz = C.TZ
    g.r = {}
    r = g.r

    # currencies; a rate row says how many units of the currency one US dollar buys
    for cur in ("CAD", "EUR"):
        c = env.ref("base." + cur)
        c.active = True
        c.rate_ids.unlink()
        r[cur] = c.id
    r["USD"] = env.ref("base.USD").id
    g.set_rates(dt.date(2025, 3, 31))

    # accounts beyond the standard US chart
    def acct(code, name, typ, **kw):
        return env["account.account"].create({"code": code, "name": name, "account_type": typ, **kw})
    acct("401000", "Service Revenue", "income")
    acct("409000", "Wholesale Volume Rebates", "income")
    acct("451000", "Interest Income", "income_other")
    acct("452000", "Sublease Income", "income_other")
    acct("509000", "Purchase Price Variance", "expense_direct_cost")
    acct("508000", "Inventory Shrinkage", "expense_direct_cost")
    acct("641500", "Depreciation", "expense_depreciation")
    acct("213000", "Accrued Expenses", "liability_current")
    acct("301100", "Opening Balances", "equity")
    g.acc = {a.code: a.id for a in env["account.account"].search([]) if a.code}
    A = g.acc

    # bank accounts
    def bank(name, code, cur):
        j = env["account.journal"].create({"name": name, "type": "bank", "code": code,
                                           "currency_id": False if cur == "USD" else r[cur]})
        return j
    chk = env["account.journal"].search([("type", "=", "bank")], limit=1)
    chk.write({"name": "First Cascade Checking", "code": "CHK"})
    js = {"CHK": chk, "SAV": bank("Sierra Credit Union Savings", "SAV", "USD"),
          "CAD": bank("Maple Commercial CAD", "CADB", "CAD"), "MER": bank("Clearwater Merchant Account", "MER", "USD")}
    for j in js.values():
        for ml in j.inbound_payment_method_line_ids:
            ml.payment_account_id = A["101403"]
        for ml in j.outbound_payment_method_line_ids:
            ml.payment_account_id = A["101404"]
    r["bank"] = {k: j.id for k, j in js.items()}
    r["bank_acct"] = {k: j.default_account_id.code for k, j in js.items()}
    r["bank_cur"] = {"CHK": "USD", "SAV": "USD", "CAD": "CAD", "MER": "USD"}
    cash = env["account.journal"].search([("type", "=", "cash")], limit=1) or env["account.journal"].create(
        {"name": "Showroom Cash", "type": "cash", "code": "CSH"})
    cash.name = "Showroom Cash"
    r["cash"], r["cash_acct"] = cash.id, cash.default_account_id.code
    for a in env["account.account"].search([("account_type", "=", "asset_cash")]):
        g.acc[a.code] = a.id
    r["misc"] = env["account.journal"].search([("type", "=", "general"), ("code", "=", "MISC")], limit=1).id
    r["sale_j"] = env["account.journal"].search([("type", "=", "sale")], limit=1).id

    # taxes
    def tax(name, pct, use="sale"):
        return env["account.tax"].create({
            "name": name, "amount": float(pct), "amount_type": "percent", "type_tax_use": use,
            "invoice_repartition_line_ids": [Command.create({"repartition_type": "base"}),
                                             Command.create({"repartition_type": "tax", "account_id": A["251000"]})],
            "refund_repartition_line_ids": [Command.create({"repartition_type": "base"}),
                                            Command.create({"repartition_type": "tax", "account_id": A["251000"]})]})
    nv, gst = tax("Nevada Sales Tax 8.265%", C.NV_TAX), tax("GST 5%", C.GST_TAX)
    r["tax"] = {"NV": nv.id, "GST": gst.id}
    co.account_sale_tax_id, co.account_purchase_tax_id = nv.id, False

    # warehouses
    wh = env["stock.warehouse"].search([], limit=1)
    wh.write({"name": "Sparks Distribution Center", "code": "SPK"})
    sh = env["stock.warehouse"].create({"name": "Showroom", "code": "SHOW", "partner_id": co.partner_id.id})
    transit = env["stock.location"].with_context(active_test=False).search(
        [("usage", "=", "transit"), ("company_id", "=", co.id)], limit=1)
    transit.active = True
    r["loc"] = {"SPK": wh.lot_stock_id.id, "SHOW": sh.lot_stock_id.id, "TRANSIT": transit.id,
                "SUPPLIER": env.ref("stock.stock_location_suppliers").id,
                "CUSTOMER": env.ref("stock.stock_location_customers").id}
    r["wh"], r["show_wh"] = wh.id, sh.id
    r["int_type"] = wh.int_type_id.id
    inv_loc = env["stock.location"].search([("usage", "=", "inventory"), ("company_id", "=", co.id)], limit=1)
    r["loc"]["INVENTORY"] = inv_loc.id

    # units, categories, products
    un, ft = env.ref("uom.product_uom_unit"), env.ref("uom.product_uom_foot")
    u = {"unit": un, "ft": ft, "pack6": env.ref("uom.product_uom_pack_6"), "dozen": env.ref("uom.product_uom_dozen")}
    for k, (name, f) in C.UOMS.items():
        if k not in u:
            u[k] = env["uom.uom"].create({"name": name, "relative_factor": f,
                                          "relative_uom_id": (ft if k.startswith("spool") else un).id})
    r["uom"] = {k: x.id for k, x in u.items()}
    r["hour"] = env.ref("uom.product_uom_hour").id
    acc_cat = {"property_account_income_categ_id": A["400000"], "property_account_expense_categ_id": A["500000"],
               "property_cost_method": "standard", "property_valuation": "real_time",
               "property_stock_valuation_account_id": A["110100"],
               "property_price_difference_account_id": A["509000"]}
    goods = env["product.category"].create({"name": "Goods", **acc_cat})
    cats = [env["product.category"].create({"name": n, "parent_id": goods.id, **acc_cat}) for n in C.CATEGORIES]
    serv = env["product.category"].create({"name": "Services", "property_account_income_categ_id": A["401000"],
                                           "property_account_expense_categ_id": A["623000"]})
    r["supplier"], r["prod"] = {}, {}
    for code, (name, cur, cc, lead, terms) in C.SUPPLIERS.items():
        p = env["res.partner"].create({"name": name, "is_company": True, "supplier_rank": 1, "ref": code,
                                       "country_id": env.ref("base." + cc.lower()).id,
                                       "property_purchase_currency_id": r[cur],
                                       "property_supplier_payment_term_id": g.term(terms)})
        r["supplier"][code] = p.id
    for name in C.SERVICE_VENDORS:
        p = env["res.partner"].create({"name": name, "is_company": True, "supplier_rank": 1, "city": "Reno",
                                       "country_id": env.ref("base.us").id,
                                       "property_supplier_payment_term_id": g.term(15)})
        r["supplier"][name] = p.id
    for code, name, cat, uom, cost, retail, whole, puom, sup, w in C.PRODUCTS:
        t = env["product.template"].create({
            "name": name, "default_code": code, "categ_id": cats[cat].id, "type": "consu", "is_storable": True,
            "uom_id": u[uom].id, "list_price": retail, "standard_price": cost, "invoice_policy": "delivery",
            "available_in_pos": True, "taxes_id": [Command.set([nv.id])], "supplier_taxes_id": [Command.clear()],
            "purchase_method": "receive",
            "seller_ids": [Command.create({"partner_id": r["supplier"][sup], "min_qty": 1,
                                           "price": g.sup_price(code), "currency_id": r[C.SUPPLIERS[sup][1]],
                                           "product_uom_id": u[puom].id, "delay": C.SUPPLIERS[sup][3]})]})
        r["prod"][code] = t.product_variant_id.id
    for code, name, price in C.SERVICES:
        t = env["product.template"].create({
            "name": name, "default_code": code, "categ_id": serv.id, "type": "service", "list_price": price,
            "uom_id": r["hour"] if code == "SRV-901" else un.id, "invoice_policy": "order",
            "taxes_id": [Command.clear()], "supplier_taxes_id": [Command.clear()]})
        r["prod"][code] = t.product_variant_id.id

    # sales teams (channels) and people
    env["crm.team"].search([]).active = False
    r["team"], r["user"] = {}, {}
    for team, people in C.SALESPEOPLE.items():
        r["team"][team] = env["crm.team"].create({"name": team, "company_id": co.id}).id
        for n in people:
            us = env["res.users"].with_context(no_reset_password=True).create({
                "name": n, "login": n.lower().replace(" ", ".") + "@tamarack-trail.example", "tz": C.TZ,
                "group_ids": [Command.set([env.ref("base.group_user").id,
                                           env.ref("sales_team.group_sale_salesman").id])]})
            r["user"][n] = us.id
            env["crm.team.member"].create({"user_id": us.id, "crm_team_id": r["team"][team]})
    r["team"]["Showroom"] = env["crm.team"].create({"name": "Showroom", "company_id": co.id}).id
    r["pl"] = {}
    r["pl"]["USD"] = env["product.pricelist"].create({"name": "Standard USD", "currency_id": r["USD"]}).id
    r["pl"]["CAD"] = env["product.pricelist"].create({"name": "Wholesale CAD", "currency_id": r["CAD"]}).id
    customers(g)

    # point of sale
    card = env["pos.payment.method"].create({"name": "Card", "journal_id": r["bank"]["MER"],
                                             "outstanding_account_id": A["101403"]})
    cashm = env["pos.payment.method"].create({"name": "Cash", "journal_id": r["cash"]})
    cfg = env["pos.config"].create({"name": "Sparks Showroom", "payment_method_ids": [Command.set([cashm.id, card.id])],
                                    "picking_type_id": sh.pos_type_id.id, "crm_team_id": r["team"]["Showroom"],
                                    "pricelist_id": r["pl"]["USD"]})
    r["pos"], r["card"], r["cashm"] = cfg.id, card.id, cashm.id
    env.flush_all()

    # opening stock and bank balances: the books start in Odoo on 1 April 2025
    inv_loc.valuation_account_id = A["301100"]
    g.stock, g.on_order = {}, {}
    total = D(0)
    moves = []
    for p in C.PRODUCTS:
        code = p[0]
        q = round(C.weekly(p) * 8 * (.4 if p[2] == 5 else 1))
        for loc, qty in (("SPK", q), ("SHOW", g.shelf(p))):
            total += g.adjust(code, loc, qty, "opening stock", moves)
    g.L("stock", doc="opening", reason="opening stock", moves=moves)
    inv_loc.valuation_account_id = A["508000"]
    g.bal = {k: D(0) for k in js}
    g.pending, g.unstated = [], {k: [] for k in js}
    for k, amt in (("CHK", "182000"), ("SAV", "90000"), ("CAD", "24000"), ("MER", "3500")):
        g.bank_line(k, dt.date(2025, 3, 31), D(amt), "Opening balance", "301100")
        g.statement(k, dt.date(2025, 3, 31))


def customers(g):
    env, r, rng = g.env, g.r, g.rng
    us, ca = env.ref("base.us").id, env.ref("base.ca").id
    st = {}
    for s in env["res.country.state"].search([("country_id", "in", [us, ca])]):
        st[(s.country_id.id, s.code)] = s.id
    g.cust = {k: [] for k in list(C.RATE_PER_WEEK) + ["Showroom"]}
    names = [a + " " + b for a in C.SHOP_A for b in C.SHOP_B]
    rng.shuffle(names)
    for team, n, states, country, cur in (("Wholesale West", 44, C.STATES_WEST, us, "USD"),
                                          ("Wholesale East", 40, C.STATES_EAST, us, "USD"),
                                          ("Canada", 22, C.PROVINCES, ca, "CAD")):
        for i in range(n):
            name, state = names.pop(), rng.choice(states)
            terms = 30 if cur == "CAD" else rng.choice([30, 30, 30, 15])
            p = env["res.partner"].create({
                "name": name, "is_company": True, "customer_rank": 1, "country_id": country,
                "state_id": st[(country, state)], "property_payment_term_id": g.term(terms),
                "property_product_pricelist": r["pl"][cur],
                "user_id": r["user"][C.SALESPEOPLE[team][i % len(C.SALESPEOPLE[team])]]})
            c = {"id": p.id, "order_as": p.id, "name": name, "state": state, "country": "CA" if country == ca else "US",
                 "terms": terms, "cur": cur, "team": team, "late": rng.choice([-3, 0, 0, 2, 4, 7, 12, 25]),
                 "weight": rng.choice([1, 1, 2, 2, 3, 5]), "rep": C.SALESPEOPLE[team][i % len(C.SALESPEOPLE[team])]}
            if rng.random() < .3:       # orders come from a named buyer at the shop
                c["order_as"] = env["res.partner"].create({
                    "name": rng.choice(C.FIRST) + " " + rng.choice(C.LAST), "parent_id": p.id, "type": "contact",
                    "function": "Buyer"}).id
            g.cust[team].append(c)
            g.L("customer", name=name, state=state, country=c["country"], currency=cur, team=team, terms=terms)
    seen = {}
    for i in range(330):
        name = rng.choice(C.FIRST) + " " + rng.choice(C.LAST)
        if name in seen:
            continue
        seen[name] = 1
        state = rng.choice(C.STATES_WEST + ["NV", "NV", "NV", "CA", "CA"] + C.STATES_EAST[:6])
        team = "Showroom" if i % 9 == 0 else "Online Store"
        if team == "Showroom":
            state = "NV"
        p = env["res.partner"].create({"name": name, "customer_rank": 1, "country_id": us,
                                       "state_id": st[(us, state)], "property_product_pricelist": r["pl"]["USD"],
                                       "email": name.lower().replace(" ", ".") + "@mail.example"})
        g.cust[team].append({"id": p.id, "order_as": p.id, "name": name, "state": state, "country": "US", "terms": 0,
                             "cur": "USD", "team": team, "late": 0, "weight": 1, "rep": "Webshop"})
        g.L("customer", name=name, state=state, country="US", currency="USD", team=team, terms=0)
