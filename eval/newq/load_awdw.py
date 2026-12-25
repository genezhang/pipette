#!/usr/bin/env python3
"""Load Microsoft's AdventureWorksDW into PostgreSQL, with its dates repaired (docs/design/new_questions.md §4).

    python3 -I load_awdw.py --files DIR --host SOCKET_DIR --port N [--dbname awdw]

DIR holds instawdbdw.sql and the CSV files of microsoft/sql-server-samples (MIT), folder
samples/databases/adventure-works/data-warehouse-install-script, commit b47eadc8. They are not in this repository.

- Tables and columns keep their names, in lower case with underscores: DimProduct.ListPrice is dim_product.list_price.
- money becomes numeric(19,4), bit boolean, tinyint smallint, float double precision, text without a length.
- Left out: pictures, and tables about the database itself (DROP below).
- Repaired: the start and end dates of product versions, the month of ledger entries, the quarter of sales
  targets, and the number of the fiscal year in dim_date from January 2011 on.
Everything the repairs rest on is checked, and the script stops if a check fails.
"""
import argparse, collections, concurrent.futures as cf, datetime as dt, os, re, subprocess, sys

DROP = {"DatabaseLog", "sysdiagrams", "AdventureWorksDWBuildVersion", "NewFactCurrencyRate"}
TYPES = {"money": "numeric(19,4)", "bit": "boolean", "tinyint": "smallint", "float": "double precision", "real": "real", "datetime": "timestamp",
         "date": "date", "int": "integer", "smallint": "smallint"}
SHIFT = dt.timedelta(185)
NEXT_CHANGE = {"2011-07-01": dt.date(2011, 12, 28), "2012-07-01": dt.date(2012, 12, 27)}   # last day of a closed version


def snake(s):
    return re.sub(r"(?<=[a-z0-9])(?=[A-Z])|(?<=[A-Z])(?=[A-Z][a-z])", "_", s).lower()


def day(s):
    return dt.date.fromisoformat(s[:10])


def month_end(s):
    """The last day of the month of the day before."""
    d = day(s) - dt.timedelta(1)
    return (d.replace(day=28) + dt.timedelta(4)).replace(day=1) - dt.timedelta(1)


def repair(table, row):
    if table == "DimProduct" and row["StartDate"]:
        end = NEXT_CHANGE[row["StartDate"][:10]] if row["EndDate"] else None
        row["StartDate"], row["EndDate"] = str(day(row["StartDate"]) - SHIFT), str(end or "")
    elif table in ("FactFinance", "FactSalesQuota"):
        d = month_end(row["Date"])
        row["Date"], row["DateKey"] = str(d), d.strftime("%Y%m%d")
        if table == "FactSalesQuota":
            row["CalendarYear"], row["CalendarQuarter"] = str(d.year), str((d.month + 2) // 3)
    elif table == "DimDate" and row["FullDateAlternateKey"][:10] >= "2011-01-01":
        row["FiscalYear"] = str(int(row["FiscalYear"]) + 1)     # named after the year it ends in, as before 2011


def parse(ddl):
    tables = collections.OrderedDict()
    for m in re.finditer(r"CREATE TABLE \[dbo\]\.\[(\w+)\]\s*\((.*?)\)\s*ON \[PRIMARY\]", ddl, re.S):
        cols = re.findall(r"^\s*\[(\w+)\]\s+\[(\w+)\](\([^)]*\))?[^\n]*?(NOT NULL|NULL)", m[2], re.M)
        tables[m[1]] = [(c, t, n == "NOT NULL") for c, t, _, n in cols]
    ddl = re.sub(r"--[^\n]*", "", ddl)
    names = lambda s: re.findall(r"\[(\w+)\]", s)
    pk = {m[1]: names(m[2]) for m in re.finditer(r"ALTER TABLE \[dbo\]\.\[(\w+)\][^;]*?PRIMARY KEY[^(]*\(([^)]*)\)", ddl)}
    uq = [(m[1], names(m[2])) for m in re.finditer(r"ALTER TABLE \[dbo\]\.\[(\w+)\][^;]*?UNIQUE NONCLUSTERED\s*\(([^)]*)\)", ddl)]
    uq += [(m[1], names(m[2])) for m in re.finditer(r"CREATE UNIQUE NONCLUSTERED INDEX \[\w+\] ON \[dbo\]\.\[(\w+)\]\s*\(([^)]*)\)", ddl)]
    fk = []
    for m in re.finditer(r"FOREIGN KEY\s*\(([^)]*)\)\s*REFERENCES \[dbo\]\.\[(\w+)\]\s*\(([^)]*)\)", ddl):
        table = re.findall(r"ALTER TABLE \[dbo\]\.\[(\w+)\]", ddl[:m.start()])[-1]
        fk.append((table, names(m[1]), m[2], names(m[3])))
    return tables, pk, uq, fk


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--files", required=True)
    ap.add_argument("--dbname", default="awdw")
    ap.add_argument("--host", required=True)
    ap.add_argument("--port", required=True)
    a = ap.parse_args()
    env = dict(os.environ, PGHOST=os.path.abspath(a.host), PGPORT=a.port, PGOPTIONS="-c client_min_messages=warning")

    def psql(sql, db=a.dbname, data=None):
        p = subprocess.run(["psql", "-X", "-q", "-At", "-v", "ON_ERROR_STOP=1", "-d", db, "-c", sql], env=env, input=data, capture_output=True)
        if p.returncode:
            sys.exit("psql: %s\n%s" % (sql[:300], p.stderr.decode()[-800:]))
        return p.stdout.decode().strip()

    with open(os.path.join(a.files, "instawdbdw.sql"), encoding="latin-1") as f:
        text = f.read()
    tables, pk, uq, fk = parse(text)
    if len(fk) != len(re.findall("FOREIGN KEY", text)):
        sys.exit("read %d foreign keys of %d" % (len(fk), len(re.findall("FOREIGN KEY", text))))
    for t in DROP:
        tables.pop(t, None)
    psql('drop database if exists "%s"' % a.dbname, "postgres")
    psql("create database \"%s\" encoding 'UTF8' locale 'C' template template0" % a.dbname, "postgres")
    psql("alter database \"%s\" set timezone to 'UTC'" % a.dbname, "postgres")

    def load(t):
        cols = tables[t]
        keep = [i for i, c in enumerate(cols) if c[1] != "varbinary"]
        psql("create table %s (%s)" % (snake(t), ", ".join(
            "%s %s%s" % (snake(cols[i][0]), TYPES.get(cols[i][1], "text"), " not null" if cols[i][2] else "") for i in keep)))
        with open(os.path.join(a.files, t + ".csv"), "rb") as f:
            raw = f.read()
        utf16 = raw[:2] in (b"\xff\xfe", b"\xfe\xff")
        out, n = [], 0
        for line in raw.decode("utf-16" if utf16 else "utf-8-sig").split("\n"):
            line = line.rstrip("\r")
            if not line:
                continue
            v = line.split("|")
            if len(v) != len(cols):
                sys.exit("%s: a row of %d fields for %d columns: %s" % (t, len(v), len(cols), line[:200]))
            row = {c[0]: x for c, x in zip(cols, v)}
            repair(t, row)
            cells = []
            for i in keep:
                c, ty = cols[i][:2]
                x = row[c].rstrip() if ty == "nchar" else row[c]
                if x == "":
                    cells.append(r"\N")
                else:       # SQL Server's export writes an empty text as a zero byte, and a missing one as nothing
                    cells.append(x.replace("\0", "").replace("\\", r"\\").replace("\t", r"\t"))
            out.append("\t".join(cells))
            n += 1
        psql("copy %s from stdin" % snake(t), data=("\n".join(out) + "\n").encode())
        got = int(psql("select count(*) from %s" % snake(t)))
        if got != n:
            sys.exit("%s: %d rows of %d" % (t, got, n))
        return t, n

    with cf.ThreadPoolExecutor(3) as ex:
        total = sum(n for _, n in ex.map(load, list(tables)))
    lst = lambda c: ", ".join(map(snake, c))
    for t, c in pk.items():
        if t in tables:
            psql("alter table %s add primary key (%s)" % (snake(t), lst(c)))
    for t, c in uq:
        if t in tables:
            psql("alter table %s add unique (%s)" % (snake(t), lst(c)))
    for t, c, u, d in fk:
        if t in tables and u in tables:
            psql("alter table %s add foreign key (%s) references %s (%s)" % (snake(t), lst(c), snake(u), lst(d)))
    psql("analyze")

    checks = [
        ("sales lines outside their product version", """select count(*) from (select product_key, order_date from fact_reseller_sales union all
            select product_key, order_date from fact_internet_sales) s join dim_product p using (product_key)
            where s.order_date::date < p.start_date::date or s.order_date::date > p.end_date::date"""),
        ("gaps or overlaps between versions", """select count(*) from (select end_date::date e, lead(start_date::date) over (partition by product_alternate_key
            order by start_date) n from dim_product) x where n is not null and n is distinct from e + 1"""),
        ("versions ending before they start", "select count(*) from dim_product where end_date < start_date"),
        ("ledger months missing", """select 37 - count(*) from (select distinct date_trunc('month', date) from fact_finance where scenario_key = 1) x"""),
        ("ledger months out of range", "select count(*) from fact_finance where date not between '2010-12-31' and '2013-12-31'"),
        ("target quarters missing", "select 12 - count(*) from (select distinct calendar_year, calendar_quarter from fact_sales_quota) x"),
        ("targets given twice for a person and quarter", """select count(*) from (select 1 from fact_sales_quota group by employee_key, calendar_year, calendar_quarter
            having count(*) > 1) x"""),
        ("days in the wrong fiscal year or quarter", """select count(*) from dim_date where fiscal_year <> extract(year from full_date_alternate_key + interval '6 months')
            or fiscal_quarter <> extract(quarter from full_date_alternate_key + interval '6 months')"""),
        ("date keys that differ from the date", """select (select count(*) from fact_finance where date_key <> to_char(date, 'YYYYMMDD')::int)
            + (select count(*) from fact_sales_quota where date_key <> to_char(date, 'YYYYMMDD')::int)
            + (select count(*) from fact_product_inventory where date_key <> to_char(movement_date, 'YYYYMMDD')::int)
            + (select count(*) from fact_currency_rate where date_key <> to_char(date, 'YYYYMMDD')::int)
            + (select count(*) from fact_internet_sales where order_date_key <> to_char(order_date, 'YYYYMMDD')::int)
            + (select count(*) from fact_reseller_sales where order_date_key <> to_char(order_date, 'YYYYMMDD')::int)"""),
    ]
    bad = 0
    for name, sql in checks:
        n = int(psql(sql))
        bad += n != 0
        print("%-50s %d" % (name, n))
    print("%d tables, %d rows, %s primary and %s foreign keys, %s" % (len(tables), total, *psql(
        "select count(*) filter (where contype='p'), count(*) filter (where contype='f') from pg_constraint where connamespace='public'::regnamespace").split("|"),
        psql("select pg_size_pretty(pg_database_size(current_database()))")))
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
