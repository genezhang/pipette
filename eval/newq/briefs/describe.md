You are documenting a data warehouse for the analysts who will use it. Write `description.md` in this folder.

The warehouse is AdventureWorksDW, Microsoft's sample warehouse of a bicycle maker, loaded into PostgreSQL 17. Table and column names are in lower case with underscores (`DimProduct.ListPrice` is
`dim_product.list_price`). Look at the data with `./q "select ..."` or `./q file.sql` (read-only, one second to one minute per query, first 200 lines shown). Explore every table before you write about it.

What is known about this copy:
- Pictures and tables about the database itself were left out. Everything else is there.
- Microsoft moved the dates of the original forward by uneven steps. In this copy three things were put right: the start and end dates of product versions, the month of ledger entries (`fact_finance.date` is
  now the last day of its month) and the quarter of sales targets (`fact_sales_quota.date` is the last day of its quarter). Say so in one sentence.
- For all purposes "today" is 31 January 2014. Some tables (stock, currency rates, the calendar) run past that day.
- Unit prices are the same number whatever the currency of the sale: check this, and say what it means for the currency of sales amounts.
- Stock is kept per row of `dim_product`, so an older version of a product has stock rows of its own, also after it was replaced. Check this and describe it.

Form:
1. A title and two or three sentences: what the company does, the period the data covers.
2. "The company": organisation, sales channels, territories, currencies, fiscal year as `dim_date` has it (look closely at which year a fiscal year is named after).
3. "How the business works", as far as the data shows it: orders and their dates, prices, discounts and promotions, products and their versions, stock, the ledger with its scenarios and accounts, sales targets.
4. "Tables": for each table a heading of exactly the form ### `table_name`, one or two sentences on what one row is, then a table with the header `| Column | Meaning |`, with the column names in backticks. Every column of
   every table must appear; several columns that belong together may share a row (`french_product_name`, `spanish_product_name`). Give the possible values where there are few. Give units and currency for amounts.
5. "Time covered": first and last date per fact table.

Rules:
- State only what you have verified in the data, or what the names make plain. Where the meaning cannot be settled from the data, say that it is not documented. Do not guess.
- Describe and do not warn: no advice on how to query, no pitfalls, no example queries.
- Plain English, short sentences.

When finished, check with a query against information_schema.columns that no table or column was missed or misspelled, fix what you find, and answer with one line: the number of tables and columns described.
