#!/usr/bin/env python3
"""Generate the pipette-eval fixture: schema.sql, schema.json and data.sql.

One spec (TABLES below) produces all three files, so the DDL and the
machine-readable description cannot drift apart. The data is pseudo-random with
a fixed seed plus a set of hand-planted rows ("plants") that make common wrong
queries return a different answer from the right one.

    python3 fixture/build_fixture.py          # rewrites the three files in place

Standard library only. The output is committed; re-running must reproduce it
byte for byte (selftest.py checks that).
"""
import datetime as dt
import json
import os
import random

SEED = 20250331
HERE = os.path.dirname(os.path.abspath(__file__))

ORDER_STATUSES = ["pending", "paid", "shipped", "delivered", "cancelled", "refunded"]
SEGMENTS = ["enterprise", "mid_market", "smb"]
DEPARTMENTS = ["sales", "support", "engineering", "finance", "operations"]
PAY_KINDS = ["charge", "refund"]
PAY_METHODS = ["card", "wire", "ach", "credit_note"]
PAY_STATUSES = ["succeeded", "failed", "pending"]
PLANS = ["starter", "team", "business", "enterprise"]
PRIORITIES = ["low", "normal", "high", "urgent"]
TICKET_STATUSES = ["open", "pending", "closed"]
TICKET_TOPICS = ["billing", "shipping", "technical", "account"]
CANCEL_REASONS = ["price", "missing_features", "switched_vendor", "out_of_business"]


def col(name, typ, nullable=False, pk=False, unique=False, fk=None, values=None, doc=""):
    return dict(name=name, type=typ, nullable=nullable, pk=pk, unique=unique,
                fk=fk, values=values, doc=doc)


TABLES = [
    dict(name="regions", doc="Sales regions. A region may have no customers and no employees.", columns=[
        col("region_id", "integer", pk=True),
        col("name", "text", unique=True),
    ]),
    dict(name="employees", doc="Staff. manager_id points at another employee (NULL for the CEO).", columns=[
        col("employee_id", "integer", pk=True),
        col("full_name", "text", doc="Not unique: two different employees can share a name."),
        col("email", "text", unique=True),
        col("department", "text", values=DEPARTMENTS),
        col("manager_id", "integer", nullable=True, fk=("employees", "employee_id"),
            doc="The employee's direct manager; NULL for the CEO."),
        col("region_id", "integer", nullable=True, fk=("regions", "region_id")),
        col("hire_date", "date"),
        col("termination_date", "date", nullable=True, doc="NULL while still employed."),
        col("salary", "numeric(10,2)", nullable=True, doc="Annual salary; NULL for contractors."),
    ]),
    dict(name="customers", doc="Customer accounts (companies). Soft-deleted rows keep their orders.", columns=[
        col("customer_id", "integer", pk=True),
        col("name", "text", doc="Not unique: two different customers can share a name."),
        col("segment", "text", values=SEGMENTS),
        col("region_id", "integer", nullable=True, fk=("regions", "region_id"),
            doc="NULL when the customer has not been assigned a region."),
        col("account_manager_id", "integer", nullable=True, fk=("employees", "employee_id"),
            doc="The employee who manages the account; NULL when unassigned."),
        col("signup_date", "date"),
        col("credit_limit", "numeric(12,2)", nullable=True, doc="NULL when no limit has been set."),
        col("deleted_at", "timestamp", nullable=True,
            doc="Soft delete marker: NULL for a live customer, otherwise when it was deleted."),
    ]),
    dict(name="addresses", doc="Postal addresses owned by a customer.", columns=[
        col("address_id", "integer", pk=True),
        col("customer_id", "integer", fk=("customers", "customer_id")),
        col("line1", "text"),
        col("city", "text"),
        col("state", "text", nullable=True, doc="Only set for US addresses."),
        col("country", "text", doc="Country name in English, e.g. 'Germany'."),
        col("postal_code", "text"),
    ]),
    dict(name="categories", doc="Product categories, a two-level tree. A category may have no products.", columns=[
        col("category_id", "integer", pk=True),
        col("name", "text", unique=True),
        col("parent_category_id", "integer", nullable=True, fk=("categories", "category_id"),
            doc="NULL for a top-level category."),
    ]),
    dict(name="products", doc="Catalog. unit_price is the current list price.", columns=[
        col("product_id", "integer", pk=True),
        col("sku", "text", unique=True),
        col("name", "text"),
        col("category_id", "integer", nullable=True, fk=("categories", "category_id"),
            doc="NULL when the product is uncategorised."),
        col("unit_price", "numeric(10,2)", doc="Current list price."),
        col("unit_cost", "numeric(10,2)", nullable=True, doc="NULL when the cost is unknown."),
        col("weight_grams", "integer", nullable=True, doc="NULL for non-physical products."),
        col("discontinued_at", "date", nullable=True, doc="NULL while the product is still sold."),
    ]),
    dict(name="orders", doc="Order headers. An order can have zero or more items and zero or more payments.", columns=[
        col("order_id", "integer", pk=True),
        col("customer_id", "integer", fk=("customers", "customer_id")),
        col("placed_at", "timestamp"),
        col("status", "text", values=ORDER_STATUSES),
        col("billing_address_id", "integer", fk=("addresses", "address_id")),
        col("shipping_address_id", "integer", nullable=True, fk=("addresses", "address_id"),
            doc="NULL for orders with nothing to ship. May belong to a different customer (drop shipping)."),
        col("sales_rep_id", "integer", nullable=True, fk=("employees", "employee_id"),
            doc="The employee who sold the order; NULL for self-service orders."),
        col("shipping_fee", "numeric(10,2)", doc="Charged once per order."),
        col("coupon_code", "text", nullable=True, doc="NULL when no coupon was used."),
        col("shipped_at", "timestamp", nullable=True),
        col("delivered_at", "timestamp", nullable=True),
    ]),
    dict(name="order_items", doc="Order lines. The same product can appear on more than one line of an order.", columns=[
        col("order_item_id", "integer", pk=True),
        col("order_id", "integer", fk=("orders", "order_id")),
        col("product_id", "integer", fk=("products", "product_id")),
        col("quantity", "integer"),
        col("unit_price", "numeric(10,2)", doc="Price per unit actually charged on this line."),
        col("discount_amount", "numeric(10,2)", nullable=True,
            doc="Discount on the whole line; NULL when no discount was given."),
    ]),
    dict(name="payments", doc="Money movements against an order: charges and refunds, several per order.", columns=[
        col("payment_id", "integer", pk=True),
        col("order_id", "integer", fk=("orders", "order_id")),
        col("paid_at", "timestamp"),
        col("kind", "text", values=PAY_KINDS),
        col("method", "text", values=PAY_METHODS),
        col("status", "text", values=PAY_STATUSES),
        col("amount", "numeric(12,2)", doc="Always positive; kind says whether it is a charge or a refund."),
    ]),
    dict(name="subscriptions", doc="Subscription periods. A customer can have several, including overlapping ones.", columns=[
        col("subscription_id", "integer", pk=True),
        col("customer_id", "integer", fk=("customers", "customer_id")),
        col("plan", "text", values=PLANS),
        col("seats", "integer"),
        col("monthly_price", "numeric(10,2)"),
        col("started_on", "date", doc="First day the subscription is active."),
        col("ended_on", "date", nullable=True,
            doc="Last day the subscription is active (inclusive); NULL while still running."),
        col("cancel_reason", "text", nullable=True, values=CANCEL_REASONS),
    ]),
    dict(name="support_tickets", doc="Support tickets raised by customers.", columns=[
        col("ticket_id", "integer", pk=True),
        col("customer_id", "integer", fk=("customers", "customer_id")),
        col("order_id", "integer", nullable=True, fk=("orders", "order_id"),
            doc="The order the ticket is about, if any."),
        col("assignee_id", "integer", nullable=True, fk=("employees", "employee_id"),
            doc="NULL while unassigned."),
        col("opened_at", "timestamp"),
        col("first_response_at", "timestamp", nullable=True),
        col("closed_at", "timestamp", nullable=True, doc="Set exactly when status is 'closed'."),
        col("priority", "text", values=PRIORITIES),
        col("status", "text", values=TICKET_STATUSES),
        col("topic", "text", nullable=True, values=TICKET_TOPICS),
        col("satisfaction_score", "integer", nullable=True,
            doc="1 to 5, given by the customer after closing; NULL when not rated."),
    ]),
]


# --------------------------------------------------------------------------
# schema.sql / schema.json
# --------------------------------------------------------------------------

def schema_sql():
    out = ["-- pipette-eval fixture schema. Generated by build_fixture.py; do not edit.",
           "-- Plain PostgreSQL: no extensions, enums, arrays, JSON or procedures.",
           "-- Legal values of low-cardinality text columns are listed in comments and",
           "-- in schema.json (no CHECK constraints, to stay portable).", ""]
    for t in reversed(TABLES):
        out.append("DROP TABLE IF EXISTS %s;" % t["name"])
    out.append("")
    for t in TABLES:
        out.append("-- %s" % t["doc"])
        out.append("CREATE TABLE %s (" % t["name"])
        lines = []
        for c in t["columns"]:
            s = "    %-20s %s" % (c["name"], c["type"])
            if c["pk"]:
                s += " PRIMARY KEY"
            elif not c["nullable"]:
                s += " NOT NULL"
            if c["unique"]:
                s += " UNIQUE"
            if c["fk"]:
                s += " REFERENCES %s (%s)" % c["fk"]
            lines.append([s, c])
        for i, (s, c) in enumerate(lines):
            if i < len(lines) - 1:
                s += ","
            notes = []
            if c["values"]:
                notes.append("one of: " + ", ".join(c["values"]))
            if c["doc"]:
                notes.append(c["doc"])
            if notes:
                s += "  -- " + " ".join(notes)
            out.append(s)
        out.append(");")
        out.append("")
    return "\n".join(out)


def schema_json():
    tables = []
    for t in TABLES:
        cols = []
        for c in t["columns"]:
            d = {"name": c["name"], "type": c["type"], "nullable": c["nullable"]}
            if c["values"]:
                d["values"] = c["values"]
            if c["doc"]:
                d["description"] = c["doc"]
            cols.append(d)
        tables.append({
            "name": t["name"],
            "description": t["doc"],
            "columns": cols,
            "primary_key": [c["name"] for c in t["columns"] if c["pk"]],
            "unique": [[c["name"]] for c in t["columns"] if c["unique"]],
            "foreign_keys": [
                {"columns": [c["name"]], "references": {"table": c["fk"][0], "columns": [c["fk"][1]]}}
                for c in t["columns"] if c["fk"]],
        })
    return {"dialect": "postgresql", "notes": [
        "All timestamps are 'timestamp without time zone'.",
        "The data covers 2023-01-01 through 2025-03-31.",
        "A soft-deleted customer (deleted_at set) is still a customer: include such rows unless a question says otherwise.",
    ], "tables": tables}


# --------------------------------------------------------------------------
# data
# --------------------------------------------------------------------------

D0 = dt.datetime(2023, 1, 1)
D1 = dt.datetime(2025, 3, 31, 23, 59, 59)
SPAN = int((D1 - D0).total_seconds())


def money(cents):
    return "%d.%02d" % (cents // 100, cents % 100)


class Gen:
    def __init__(self):
        self.r = random.Random(SEED)
        self.rows = {t["name"]: [] for t in TABLES}

    def ts(self, lo=D0, hi=D1):
        return lo + dt.timedelta(seconds=self.r.randrange(int((hi - lo).total_seconds()) + 1))

    def add(self, table, **kw):
        cols = [c["name"] for c in next(t for t in TABLES if t["name"] == table)["columns"]]
        assert set(kw) == set(cols), (table, set(kw) ^ set(cols))
        self.rows[table].append([kw[c] for c in cols])
        return kw

    # -- dimension tables ---------------------------------------------------
    def regions(self):
        for i, n in enumerate(["North America", "EMEA", "APAC", "LATAM", "UK & Ireland",
                               "Nordics", "Antarctica"], 1):
            self.add("regions", region_id=i, name=n)   # 7 = Antarctica: nobody

    def employees(self):
        r = self.r
        first = ["Alex", "Sam", "Jordan", "Taylor", "Morgan", "Casey", "Riley", "Jamie", "Avery",
                 "Quinn", "Dana", "Robin", "Kai", "Noor", "Ines", "Mateo", "Priya", "Chen", "Olu", "Freya"]
        last = ["Kim", "Garcia", "Novak", "Okafor", "Lindqvist", "Tanaka", "Moreau", "Silva", "Haddad",
                "Brown", "Ivanov", "Nguyen", "Schmidt", "Rossi", "Clark"]
        names = []
        seen = set()
        while len(names) < 58:
            n = r.choice(first) + " " + r.choice(last)
            if n not in seen:
                seen.add(n)
                names.append(n)
        emps = []
        # 1 CEO, 5 department heads, then team leads and staff
        def mk(eid, name, dept, mgr, hire):
            reg = r.choice([1, 1, 2, 2, 3, 4, 5, 6])
            if r.random() < 0.12:
                reg = None
            sal = None if r.random() < 0.12 else r.randrange(42, 160) * 100000
            term = None
            if r.random() < 0.15:
                term = hire + dt.timedelta(days=r.randrange(200, 900))
                if term > dt.date(2025, 3, 31):
                    term = None
            e = dict(employee_id=eid, full_name=name, email="e%03d@example.com" % eid,
                     department=dept, manager_id=mgr, region_id=reg, hire_date=hire,
                     termination_date=term, salary=sal)
            emps.append(e)
            return e
        ni = iter(names)
        mk(1, next(ni), "operations", None, dt.date(2015, 3, 2))
        emps[0]["salary"] = 25000000
        emps[0]["termination_date"] = None
        heads = {}
        for i, d in enumerate(DEPARTMENTS):
            heads[d] = mk(2 + i, next(ni), d, 1, dt.date(2016, 1, 4) + dt.timedelta(days=97 * i))
            heads[d]["termination_date"] = None
        eid = 7
        leads = {d: [] for d in DEPARTMENTS}
        for d, n in [("sales", 3), ("support", 2), ("engineering", 2), ("finance", 1), ("operations", 1)]:
            for _ in range(n):
                e = mk(eid, next(ni), d, heads[d]["employee_id"],
                       dt.date(2017, 1, 1) + dt.timedelta(days=r.randrange(0, 1500)))
                e["termination_date"] = None
                leads[d].append(e)
                eid += 1
        for d, n in [("sales", 14), ("support", 12), ("engineering", 8), ("finance", 4), ("operations", 5)]:
            for _ in range(n):
                mgr = r.choice(leads[d])
                mk(eid, next(ni), d, mgr["employee_id"],
                   dt.date(2018, 1, 1) + dt.timedelta(days=r.randrange(0, 2400)))
                eid += 1
        # plants: duplicate names (two pairs), an employee paid more than their manager,
        # salary ties, a staff member whose manager has no salary on record
        mk(eid, emps[20]["full_name"], "support", leads["support"][0]["employee_id"], dt.date(2022, 5, 16)); eid += 1
        mk(eid, emps[9]["full_name"], "sales", leads["sales"][1]["employee_id"], dt.date(2023, 2, 1)); eid += 1
        leads["sales"][0]["salary"] = 9800000
        leads["sales"][1]["salary"] = None
        leads["support"][0]["salary"] = 8800000
        n_over = 0
        for e in emps:
            if e["manager_id"] == leads["sales"][0]["employee_id"] and n_over < 2:
                e["salary"] = 11200000 + n_over * 50000
                n_over += 1
            if e["manager_id"] == leads["support"][0]["employee_id"] and e["salary"] is not None and n_over < 4:
                e["salary"] = 8800000  # equal to the manager's: not "more than"
                n_over += 1
        self.emps = emps
        for e in emps:
            self.add("employees", **e)

    def customers(self):
        r = self.r
        a = ["Acme", "Globex", "Initech", "Umbra", "Vertex", "Nimbus", "Kestrel", "Orchid", "Pinnacle",
             "Quartz", "Redwood", "Solstice", "Tundra", "Vantage", "Wavelength", "Zenith", "Borealis",
             "Cobalt", "Driftwood", "Ember", "Fathom", "Granite", "Harbor", "Juniper", "Lumen"]
        b = ["Labs", "Systems", "Logistics", "Foods", "Partners", "Robotics", "Media", "Health",
             "Energy", "Retail", "Analytics", "Freight", "Studios", "Works", "Group", "Trading"]
        pool = [x + " " + y for x in a for y in b]
        r.shuffle(pool)
        sales = [e["employee_id"] for e in self.emps if e["department"] == "sales"]
        self.sales = sales
        custs = []
        for cid in range(1, 401):
            name = pool[cid - 1]
            seg = r.choices(SEGMENTS, weights=[15, 30, 55])[0]
            reg = r.choices([1, 2, 3, 4, 5, 6], weights=[30, 25, 15, 10, 12, 8])[0]
            if r.random() < 0.07:
                reg = None
            am = r.choice(sales[:14]) if r.random() > 0.16 else None
            signup = (D0 - dt.timedelta(days=400) + dt.timedelta(days=r.randrange(0, 1150))).date()
            if seg == "enterprise":
                cl = r.choice([None, 10000000, 25000000, 50000000, 50000000])
            else:
                cl = r.choice([None, None, 500000, 1000000, 2500000, 2500000, 5000000])
            deleted = None
            if r.random() < 0.06:
                deleted = self.ts(dt.datetime(2024, 1, 1), D1)
            custs.append(dict(customer_id=cid, name=name, segment=seg, region_id=reg,
                              account_manager_id=am, signup_date=signup, credit_limit=cl,
                              deleted_at=deleted))
        # plants: duplicate customer names (different companies with the same name)
        for (x, y) in [(11, 212), (37, 305), (58, 59), (90, 344), (123, 124), (160, 381), (201, 14)]:
            custs[y - 1]["name"] = custs[x - 1]["name"]
        for cid in (58, 59):                       # same name, same segment and region
            custs[cid - 1].update(segment="enterprise", region_id=6, deleted_at=None)
        for cid in (11, 212):
            custs[cid - 1].update(segment="enterprise", deleted_at=None)
        self.custs = custs
        for c in custs:
            self.add("customers", **c)

    def addresses(self):
        r = self.r
        places = [("United States", ["Austin", "Boston", "Denver", "Seattle", "Portland", "Springfield"],
                   ["TX", "MA", "CO", "WA", "OR", "IL"]),
                  ("Canada", ["Toronto", "Vancouver"], None),
                  ("Germany", ["Berlin", "Munich", "Hamburg"], None),
                  ("France", ["Paris", "Lyon"], None),
                  ("United Kingdom", ["London", "Leeds"], None),
                  ("Ireland", ["Dublin"], None),
                  ("Sweden", ["Stockholm", "Uppsala"], None),
                  ("Norway", ["Oslo"], None),
                  ("Japan", ["Tokyo", "Osaka"], None),
                  ("Australia", ["Sydney"], None),
                  ("Brazil", ["Sao Paulo"], None),
                  ("Mexico", ["Mexico City"], None)]
        by_region = {1: [0, 0, 0, 1], 2: [2, 2, 3, 3], 3: [8, 8, 9], 4: [10, 11], 5: [4, 4, 5],
                     6: [6, 6, 7], None: [0, 2, 4, 8]}
        self.addr = {}
        self.addr_country = {}
        aid = 1
        for c in self.custs:
            n = r.choices([1, 2, 3], weights=[40, 40, 20])[0]
            self.addr[c["customer_id"]] = []
            for k in range(n):
                pi = r.choice(by_region[c["region_id"]])
                if k > 0 and r.random() < 0.35:
                    pi = r.randrange(len(places))      # a site in another country
                country, cities, states = places[pi]
                ci = r.randrange(len(cities))
                self.add("addresses", address_id=aid, customer_id=c["customer_id"],
                         line1="%d %s St" % (r.randrange(1, 999), r.choice(["Main", "Oak", "Mill", "Canal", "Station"])),
                         city=cities[ci], state=states[ci] if states else None, country=country,
                         postal_code="%05d" % r.randrange(1000, 99999))
                self.addr[c["customer_id"]].append(aid)
                self.addr_country[aid] = country
                aid += 1

    def categories(self):
        cats = [(1, "Hardware", None), (2, "Software", None), (3, "Services", None), (4, "Accessories", None),
                (5, "Sensors", 1), (6, "Gateways", 1), (7, "Controllers", 1),
                (8, "Analytics Suite", 2), (9, "Device Management", 2),
                (10, "Installation", 3), (11, "Training", 3),          # 11: empty
                (12, "Cables", 4), (13, "Mounts", 4),
                (14, "Legacy", None), (15, "Gift Cards", None),       # 14, 15: empty
                (16, "Starter Kits", 1)]                               # small: exactly 3 products
        for cid, n, p in cats:
            self.add("categories", category_id=cid, name=n, parent_category_id=p)

    def products(self):
        r = self.r
        leaf = [5, 5, 5, 6, 6, 7, 7, 8, 9, 9, 10, 12, 12, 13]
        price_points = [900, 1900, 2900, 4900, 4900, 9900, 9900, 14900, 19900, 24900, 49900, 99900]
        prods = []
        for pid in range(1, 118):
            cat = r.choice(leaf)
            price = r.choice(price_points)
            if cat in (12, 13):
                price = r.choice([900, 1900, 1900, 2900])
            cost = None if r.random() < 0.15 else int(price * r.choice([0.3, 0.4, 0.5, 0.6, 0.7]))
            weight = None if cat in (8, 9, 10) else r.choice([50, 120, 250, 250, 400, 800, 1500, 2300])
            disc = None
            if r.random() < 0.12:
                disc = dt.date(2023, 6, 1) + dt.timedelta(days=r.randrange(0, 600))
            prods.append(dict(product_id=pid, sku="SKU-%04d" % (1000 + pid * 7),
                              name="%s %s %d" % (r.choice(["Aero", "Terra", "Hydro", "Pyro", "Volt", "Flux"]),
                                                 r.choice(["Node", "Hub", "Link", "Core", "Edge", "Probe"]),
                                                 100 + pid),
                              category_id=cat, unit_price=price, unit_cost=cost,
                              weight_grams=weight, discontinued_at=disc))
        # plants
        for pid in (3, 41, 77, 110, 115):          # uncategorised
            prods[pid - 1]["category_id"] = None
        for pid in (20, 21, 22):                   # Starter Kits: exactly three products
            prods[pid - 1].update(category_id=16, unit_price=29900, discontinued_at=None, weight_grams=1500)
        for pid in (30, 64, 99):                   # three-way tie for the highest list price
            prods[pid - 1]["unit_price"] = 129900
        for p in prods:
            if p["unit_price"] > 99900 and p["product_id"] not in (30, 64, 99):
                p["unit_price"] = 99900
        for pid in (30, 31, 32, 33, 34, 35):       # the dearest products have unknown cost
            prods[pid - 1]["unit_cost"] = None
        prods[63]["unit_cost"] = 77940
        prods[98]["unit_cost"] = 64950
        self.never_ordered = {8, 19, 45, 46, 72, 88, 101, 110, 116, 117}
        self.prods = prods
        for p in prods:
            self.add("products", **p)

    # -- orders, items, payments -------------------------------------------
    def orders(self):
        r = self.r
        cust_ids = [c["customer_id"] for c in self.custs]
        no_orders = set(r.sample(cust_ids, 46)) - {58, 59, 11, 212}
        no_orders |= {123, 201}
        weights = []
        for cid in cust_ids:
            if cid in no_orders:
                weights.append(0)
            else:
                seg = self.custs[cid - 1]["segment"]
                weights.append(r.choice([1, 2, 3, 5, 8]) * {"enterprise": 3, "mid_market": 2, "smb": 1}[seg])
        self.no_orders = no_orders
        sellable = [p for p in self.prods if p["product_id"] not in self.never_ordered]
        reps = [e for e in self.sales if e not in self.sales[-4:-2]]   # two sales people never sell
        planted_times = [dt.datetime(2023, 12, 31, 23, 59, 59), dt.datetime(2024, 1, 1, 0, 0, 0),
                         dt.datetime(2024, 3, 1, 0, 0, 0), dt.datetime(2024, 3, 31, 9, 15, 0),
                         dt.datetime(2024, 3, 31, 18, 40, 12), dt.datetime(2024, 3, 31, 23, 59, 59),
                         dt.datetime(2024, 4, 1, 0, 0, 0), dt.datetime(2024, 2, 29, 12, 0, 0),
                         dt.datetime(2024, 12, 31, 23, 30, 0), dt.datetime(2025, 1, 1, 0, 0, 0),
                         dt.datetime(2024, 9, 30, 23, 59, 59), dt.datetime(2024, 10, 1, 0, 0, 0)]
        coupons = ["WELCOME10", "WELCOME10", "SPRING24", "PARTNER", "BULK5"]
        orders, items, pays = [], [], []
        iid = 1
        n_orders = 2600
        for oid in range(1, n_orders + 1):
            cid = r.choices(cust_ids, weights=weights)[0]
            placed = self.ts()
            if oid <= len(planted_times):
                placed = planted_times[oid - 1]
            age_days = (D1 - placed).days
            if age_days < 10:
                status = r.choices(ORDER_STATUSES, weights=[45, 30, 15, 0, 10, 0])[0]
            else:
                status = r.choices(ORDER_STATUSES, weights=[3, 8, 9, 60, 12, 8])[0]
            a = self.addr[cid]
            bill = a[0]
            ship = r.choice(a)
            x = r.random()
            if x < 0.08:
                ship = None
            elif x < 0.12:
                other = r.choice(cust_ids)
                ship = r.choice(self.addr[other])          # drop shipping
            rep = None if r.random() < 0.2 else r.choice(reps)
            fee = 0 if ship is None else r.choice([0, 0, 990, 990, 1500, 2500, 4900])
            coupon = r.choice(coupons) if r.random() < 0.3 else None
            shipped = delivered = None
            if status in ("shipped", "delivered", "refunded"):
                shipped = placed + dt.timedelta(hours=r.randrange(4, 120))
            if status == "delivered" or (status == "refunded" and r.random() < 0.7):
                delivered = shipped + dt.timedelta(hours=r.randrange(20, 240))
            o = dict(order_id=oid, customer_id=cid, placed_at=placed, status=status,
                     billing_address_id=bill, shipping_address_id=ship, sales_rep_id=rep,
                     shipping_fee=fee, coupon_code=coupon, shipped_at=shipped, delivered_at=delivered)
            orders.append(o)
            # items
            n_items = r.choices([1, 2, 3, 4, 5, 6, 8], weights=[22, 25, 20, 14, 9, 6, 4])[0]
            if status == "pending" and r.random() < 0.15:
                n_items = 0                                  # an order with no lines yet
            total = fee
            chosen = []
            for k in range(n_items):
                p = r.choice(sellable)
                if k > 0 and r.random() < 0.06:
                    p = chosen[0]                            # same product on two lines
                chosen.append(p)
                qty = r.choices([1, 2, 3, 5, 10, 20], weights=[35, 25, 15, 12, 9, 4])[0]
                up = int(round(p["unit_price"] * r.choice([1, 1, 1, 0.9, 0.8])))
                line = qty * up
                x = r.random()
                disc = None if x < 0.6 else (0 if x < 0.68 else int(line * r.choice([0.05, 0.1, 0.15])))
                items.append(dict(order_item_id=iid, order_id=oid, product_id=p["product_id"],
                                  quantity=qty, unit_price=up, discount_amount=disc))
                iid += 1
                total += line - (disc or 0)
            o["_total"] = total
        self.orders_l, self.items_l = orders, items
        self.plant_orders()
        self.payments()
        for o in self.orders_l:
            o = {k: v for k, v in o.items() if not k.startswith("_")}
            self.add("orders", **o)
        for it in self.items_l:
            self.add("order_items", **it)

    def plant_orders(self):
        """Hand-made rows that pin down specific traps."""
        orders, items = self.orders_l, self.items_l
        oid = len(orders) + 1
        iid = len(items) + 1

        def order(cid, placed, status="delivered", ship="own", rep=None, fee=990, lines=()):
            nonlocal oid, iid
            a = self.addr[cid]
            o = dict(order_id=oid, customer_id=cid, placed_at=placed, status=status,
                     billing_address_id=a[0], shipping_address_id=a[-1] if ship == "own" else ship,
                     sales_rep_id=rep, shipping_fee=fee, coupon_code=None,
                     shipped_at=placed + dt.timedelta(days=1) if status == "delivered" else None,
                     delivered_at=placed + dt.timedelta(days=3) if status == "delivered" else None)
            total = fee
            for pid, qty in lines:
                up = self.prods[pid - 1]["unit_price"]
                items.append(dict(order_item_id=iid, order_id=oid, product_id=pid, quantity=qty,
                                  unit_price=up, discount_amount=None))
                iid += 1
                total += qty * up
            o["_total"] = total
            orders.append(o)
            oid += 1
            return o

        # customers who bought every Starter Kit product (20, 21, 22); others bought some
        for cid, pids in [(58, (20, 21, 22)), (11, (20, 21, 22)), (250, (20, 21, 22)),
                          (59, (20, 21)), (212, (20,)), (300, (21, 22)), (17, (22,))]:
            if cid in self.no_orders:
                self.no_orders.discard(cid)
            for k, pid in enumerate(pids):
                order(cid, dt.datetime(2024, 5, 6 + k, 10, 0, 0), lines=[(pid, 1 + k), (12, 2)])
        # two orders by one customer at the very same instant (window-frame peers)
        for cid in (58, 250):
            t = dt.datetime(2024, 11, 15, 16, 0, 0)
            order(cid, t, fee=1500, lines=[(5, 1)])
            order(cid, t, fee=2500, lines=[(6, 2)])
            order(cid, t + dt.timedelta(days=20), fee=4900, lines=[(7, 1)])
        # a customer whose two most recent orders share a timestamp but not a status
        t = dt.datetime(2025, 3, 28, 12, 0, 0)
        order(59, t, status="paid", lines=[(5, 2)])
        order(59, t, status="pending", lines=[(6, 1)])

    def payments(self):
        r = self.r
        pays = []
        pid = 1

        def pay(o, when, kind, status, amount, method=None):
            nonlocal pid
            pays.append(dict(payment_id=pid, order_id=o["order_id"], paid_at=when, kind=kind,
                             method=method or r.choices(PAY_METHODS, weights=[55, 20, 20, 5])[0],
                             status=status, amount=amount))
            pid += 1

        for o in self.orders_l:
            total, st, t0 = o["_total"], o["status"], o["placed_at"]
            if total == 0:
                continue
            if st == "pending":
                if r.random() < 0.25:
                    pay(o, t0 + dt.timedelta(minutes=5), "charge", "failed", total)
                continue
            if st == "cancelled":
                x = r.random()
                if x < 0.2:
                    pay(o, t0 + dt.timedelta(minutes=5), "charge", "failed", total)
                elif x < 0.45:
                    pay(o, t0 + dt.timedelta(minutes=5), "charge", "succeeded", total)
                    pay(o, t0 + dt.timedelta(days=2), "refund", "succeeded", total)
                continue
            if r.random() < 0.14:
                pay(o, t0 + dt.timedelta(minutes=2), "charge", "failed", total)
            n = r.choices([1, 2, 3], weights=[62, 28, 10])[0]
            if n > 1 and r.random() < 0.5:
                part = total // n                    # equal instalments: equal amounts on one order
                parts = [part] * (n - 1) + [total - part * (n - 1)]
            elif n > 1:
                cut = sorted(r.sample(range(1, total), n - 1)) if total > n else [1] * (n - 1)
                parts = [b - a for a, b in zip([0] + cut, cut + [total])]
            else:
                parts = [total]
            method = r.choices(PAY_METHODS, weights=[55, 20, 20, 5])[0]
            for k, amt in enumerate(parts):
                status = "succeeded"
                if k == len(parts) - 1 and n > 1 and r.random() < 0.08:
                    status = "pending"               # last instalment still outstanding
                m = method if r.random() < 0.8 else None
                pay(o, t0 + dt.timedelta(minutes=10, days=30 * k), "charge", status, amt, m)
            if st == "refunded":
                if r.random() < 0.3 and total > 2:
                    half = total // 2
                    pay(o, t0 + dt.timedelta(days=9), "refund", "succeeded", half)
                    pay(o, t0 + dt.timedelta(days=11), "refund", "succeeded", total - half)
                else:
                    pay(o, t0 + dt.timedelta(days=9), "refund", "succeeded", total)
            elif st == "delivered" and r.random() < 0.05:
                pay(o, t0 + dt.timedelta(days=14), "refund", "succeeded", max(1, total // 10))
        for p in pays:
            self.add("payments", **p)

    # -- subscriptions and tickets -----------------------------------------
    def subscriptions(self):
        r = self.r
        price = {"starter": 4900, "team": 19900, "business": 49900, "enterprise": 149900}
        sid = 1
        subs = []
        for c in self.custs:
            cid = c["customer_id"]
            if r.random() < 0.3 and cid not in (58, 59, 123, 201):
                continue
            n = r.choices([1, 2, 3], weights=[50, 35, 15])[0]
            start = dt.date(2022, 6, 1) + dt.timedelta(days=30 * r.randrange(0, 24))
            start = start.replace(day=1) if r.random() < 0.7 else start
            pi = r.randrange(0, 3)
            for k in range(n):
                plan = PLANS[min(3, max(0, pi + k * r.choice([0, 1, 1, -1])))]
                last = (k == n - 1)
                end = None
                if not last or r.random() < 0.35:
                    months = r.randrange(2, 14)
                    y, m = divmod(start.month - 1 + months, 12)
                    end = dt.date(start.year + y, m + 1, 1) - dt.timedelta(days=1)   # a month end
                    if end > dt.date(2025, 3, 31):
                        end = None
                reason = r.choice(CANCEL_REASONS + [None]) if (end is not None and last) else None
                subs.append(dict(subscription_id=sid, customer_id=cid, plan=plan,
                                 seats=r.choice([1, 3, 5, 5, 10, 25, 50, 100]),
                                 monthly_price=price[plan] if r.random() < 0.8 else int(price[plan] * 0.85),
                                 started_on=start, ended_on=end, cancel_reason=reason))
                sid += 1
                if end is None:
                    break
                # next period: usually the day after, sometimes overlapping, sometimes after a gap
                x = r.random()
                start = end + dt.timedelta(days=1) if x < 0.7 else (
                    end - dt.timedelta(days=r.randrange(10, 60)) if x < 0.85 else
                    end + dt.timedelta(days=r.randrange(20, 120)))
        # plants: two subscriptions of one customer starting the same day (latest-per-group tie),
        # and subscriptions that start or end exactly on 2024-06-30
        for cid, plan_a, plan_b in [(58, "team", "business"), (123, "starter", "enterprise"), (300, "business", "team")]:
            for plan in (plan_a, plan_b):
                subs.append(dict(subscription_id=sid, customer_id=cid, plan=plan, seats=10,
                                 monthly_price=price[plan], started_on=dt.date(2025, 2, 1),
                                 ended_on=None, cancel_reason=None))
                sid += 1
        for cid, s, e in [(201, dt.date(2024, 6, 30), None), (17, dt.date(2024, 1, 1), dt.date(2024, 6, 30)),
                          (18, dt.date(2024, 7, 1), None), (19, dt.date(2023, 7, 1), dt.date(2024, 6, 29))]:
            subs.append(dict(subscription_id=sid, customer_id=cid, plan="team", seats=5,
                             monthly_price=19900, started_on=s, ended_on=e,
                             cancel_reason=None))
            sid += 1
        for s in subs:
            self.add("subscriptions", **s)

    def tickets(self):
        r = self.r
        support = [e["employee_id"] for e in self.emps if e["department"] == "support"]
        idle = set(support[-3:])                       # support staff who never get a ticket
        support = [e for e in support if e not in idle]
        cust_ids = [c["customer_id"] for c in self.custs]
        quiet = set(r.sample(cust_ids, 130)) - {58, 59, 11, 212}
        weights = [0 if c in quiet else r.choice([1, 1, 2, 4, 9]) for c in cust_ids]
        by_cust = {}
        for o in self.orders_l:
            by_cust.setdefault(o["customer_id"], []).append(o)
        tix = []
        tid = 1

        def ticket(cid, opened, status, prio, assignee="pick", score="pick", order=None, close_h=None):
            nonlocal tid
            if assignee == "pick":
                assignee = None if r.random() < 0.1 else r.choice(support)
            first = closed = None
            if status != "open" or r.random() < 0.5:
                first = opened + dt.timedelta(minutes=r.randrange(3, 2000))
            if status == "closed":
                h = close_h if close_h is not None else r.choice([2, 5, 11, 20, 23, 26, 30, 47, 50, 90, 200, 500])
                closed = opened + dt.timedelta(hours=h, minutes=r.randrange(0, 50))
                if first is None or first > closed:
                    first = opened + (closed - opened) / 2
                if score == "pick":
                    score = None if r.random() < 0.45 else r.choices([1, 2, 3, 4, 5], weights=[8, 10, 20, 32, 30])[0]
            else:
                score = None
            tix.append(dict(ticket_id=tid, customer_id=cid, order_id=order, assignee_id=assignee,
                            opened_at=opened, first_response_at=first, closed_at=closed,
                            priority=prio, status=status,
                            topic=r.choice(TICKET_TOPICS + [None]), satisfaction_score=score))
            tid += 1

        for _ in range(1500):
            cid = r.choices(cust_ids, weights=weights)[0]
            opened = self.ts()
            recent = (D1 - opened).days < 20
            status = r.choices(TICKET_STATUSES, weights=[50, 25, 25] if recent else [5, 5, 90])[0]
            prio = r.choices(PRIORITIES, weights=[20, 50, 22, 8])[0]
            order = None
            if cid in by_cust and r.random() < 0.4:
                cand = [o for o in by_cust[cid] if o["placed_at"] <= opened]
                if cand:
                    order = r.choice(cand)["order_id"]
            ticket(cid, opened, status, prio, order=order)
        # plants: both same-named customers have open tickets; boundary timestamps
        for cid in (58, 59, 11, 212, 58):
            ticket(cid, dt.datetime(2025, 3, 20, 9, 0, 0) + dt.timedelta(hours=cid), "open", "high")
        ticket(58, dt.datetime(2025, 3, 21, 9, 0, 0), "pending", "urgent")
        ticket(59, dt.datetime(2025, 3, 22, 9, 0, 0), "pending", "low")
        ticket(11, dt.datetime(2024, 12, 31, 23, 59, 59), "closed", "low", close_h=30)
        ticket(11, dt.datetime(2025, 1, 1, 0, 0, 0), "closed", "urgent", close_h=23)
        for t in tix:
            self.add("support_tickets", **t)

    def build(self):
        self.regions()
        self.employees()
        self.customers()
        self.addresses()
        self.categories()
        self.products()
        self.orders()
        self.subscriptions()
        self.tickets()
        return self


MONEY_COLS = {"salary", "credit_limit", "unit_price", "unit_cost", "shipping_fee", "discount_amount",
              "amount", "monthly_price"}


def lit(v, colname):
    if v is None:
        return "NULL"
    if colname in MONEY_COLS:
        return money(v)
    if isinstance(v, bool):
        return "TRUE" if v else "FALSE"
    if isinstance(v, int):
        return str(v)
    if isinstance(v, dt.datetime):
        return "'%s'" % v.strftime("%Y-%m-%d %H:%M:%S")
    if isinstance(v, dt.date):
        return "'%s'" % v.isoformat()
    return "'" + str(v).replace("'", "''") + "'"


def data_sql(g):
    out = ["-- pipette-eval fixture data. Generated by build_fixture.py (seed %d); do not edit." % SEED,
           "BEGIN;"]
    for t in TABLES:
        cols = [c["name"] for c in t["columns"]]
        rows = g.rows[t["name"]]
        for i in range(0, len(rows), 200):
            out.append("INSERT INTO %s (%s) VALUES" % (t["name"], ", ".join(cols)))
            chunk = rows[i:i + 200]
            for j, row in enumerate(chunk):
                out.append("(" + ", ".join(lit(v, c) for v, c in zip(row, cols)) + ")" +
                           ("," if j < len(chunk) - 1 else ";"))
    out.append("COMMIT;")
    return "\n".join(out) + "\n"


def render():
    g = Gen().build()
    return {
        "schema.sql": schema_sql() + "\n",
        "schema.json": json.dumps(schema_json(), indent=2) + "\n",
        "data.sql": data_sql(g),
    }, {t: len(r) for t, r in g.rows.items()}


def main():
    files, counts = render()
    for name, text in files.items():
        with open(os.path.join(HERE, name), "w") as f:
            f.write(text)
    for t, n in counts.items():
        print("%-16s %6d rows" % (t, n))


if __name__ == "__main__":
    main()
