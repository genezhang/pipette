//! A PostgreSQL-compatible server as a [`Database`], and a catalog read from
//! its `information_schema`.

use std::collections::BTreeMap;

use tokio_postgres::{NoTls, SimpleQueryMessage};

use crate::catalog::{CatalogDef, ColumnDef, ForeignKeyDef, TableDef, Type};
use crate::run::{Database, QueryResult};

pub struct PgDatabase {
    runtime: tokio::runtime::Runtime,
    client: tokio_postgres::Client,
}

impl PgDatabase {
    /// `conn` is a libpq-style string: `host=127.0.0.1 port=5433 user=postgres dbname=shop`.
    pub fn connect(conn: &str) -> Result<PgDatabase, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let client = runtime.block_on(async {
            let (client, connection) = tokio_postgres::connect(conn, NoTls)
                .await
                .map_err(|e| e.to_string())?;
            tokio::spawn(async move {
                // The client reports a broken connection on its next query.
                let _ = connection.await;
            });
            Ok::<_, String>(client)
        })?;
        // Every transaction of this session is read-only unless it says
        // otherwise, so a statement that escaped the runner's read-only
        // snapshot (a COMMIT smuggled into the text) still cannot write. A
        // server without the setting keeps the snapshot as the only guard.
        let _ = runtime
            .block_on(client.simple_query("SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY"));
        Ok(PgDatabase { runtime, client })
    }
}

fn describe(e: &tokio_postgres::Error) -> String {
    match e.as_db_error() {
        Some(db) => format!("{} (SQLSTATE {})", db.message(), db.code().code()),
        None => e.to_string(),
    }
}

impl Database for PgDatabase {
    fn prepare(&mut self, sql: &str) -> Result<Option<usize>, String> {
        // The extended protocol refuses text with more than one command.
        self.runtime
            .block_on(self.client.prepare(sql))
            .map(|st| Some(st.columns().len()))
            .map_err(|e| describe(&e))
    }

    fn query(&mut self, sql: &str) -> Result<QueryResult, String> {
        let messages = self
            .runtime
            .block_on(self.client.simple_query(sql))
            .map_err(|e| describe(&e))?;
        let mut out = QueryResult::default();
        for m in messages {
            match m {
                SimpleQueryMessage::RowDescription(cols) => {
                    out.columns = cols.iter().map(|c| c.name().to_string()).collect();
                }
                SimpleQueryMessage::Row(row) => {
                    if out.columns.is_empty() {
                        out.columns = row.columns().iter().map(|c| c.name().to_string()).collect();
                    }
                    out.rows.push(
                        (0..row.len())
                            .map(|i| row.get(i).map(|s| s.to_string()))
                            .collect(),
                    );
                }
                _ => {}
            }
        }
        Ok(out)
    }
}

fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn cell(row: &[Option<String>], i: usize) -> String {
    row.get(i).cloned().flatten().unwrap_or_default()
}

/// Read tables, keys and foreign keys of `schema` from `information_schema`.
/// With `max_values > 0`, a text column with at most that many distinct
/// values gets them listed, so string literals can be checked.
pub fn introspect(
    db: &mut dyn Database,
    schema: &str,
    max_values: usize,
) -> Result<CatalogDef, String> {
    let sch = lit(schema);
    let cols = db.query(&format!(
        "SELECT c.table_name, c.column_name, c.data_type, c.is_nullable \
         FROM information_schema.columns c \
         JOIN information_schema.tables t ON t.table_schema = c.table_schema AND t.table_name = c.table_name \
         WHERE c.table_schema = {sch} AND t.table_type = 'BASE TABLE' \
         ORDER BY c.table_name, c.ordinal_position"
    ))?;
    let mut tables: Vec<TableDef> = Vec::new();
    for r in &cols.rows {
        let name = cell(r, 0);
        if tables.last().map(|t| t.name.as_str()) != Some(name.as_str()) {
            tables.push(TableDef {
                name: name.clone(),
                columns: Vec::new(),
                primary_key: Vec::new(),
                unique: Vec::new(),
                foreign_keys: Vec::new(),
            });
        }
        if let Some(t) = tables.last_mut() {
            t.columns.push(ColumnDef {
                name: cell(r, 1),
                ty: cell(r, 2),
                nullable: !cell(r, 3).eq_ignore_ascii_case("NO"),
                values: None,
            });
        }
    }
    // Keys and foreign keys come from pg_constraint: information_schema hides
    // them from a role that can only SELECT, cannot tell two foreign keys of
    // the same name on different tables apart, and loses the referenced schema.
    // A server without that catalog (or with an empty one) gets the
    // information_schema reading, minus
    // any foreign key it cannot attribute to one table.
    match constraints_pg(db, &sch) {
        // No rows may be a server whose pg_constraint is an empty stand-in.
        Ok(rows) if !rows.is_empty() => apply_constraints(&mut tables, schema, &rows),
        _ => apply_constraints(&mut tables, schema, &constraints_info(db, &sch)?),
    }
    // A key on an inheritance parent is not enforced across its children,
    // whose rows `FROM parent` also reads: it is not a key of what is queried.
    if let Ok(parents) = db.query(&format!(
        "SELECT DISTINCT r.relname FROM pg_catalog.pg_inherits i \
         JOIN pg_catalog.pg_class r ON r.oid = i.inhparent \
         JOIN pg_catalog.pg_namespace n ON n.oid = r.relnamespace \
         WHERE n.nspname = {sch} AND r.relkind = 'r'"
    )) {
        for r in &parents.rows {
            if let Some(t) = tables.iter_mut().find(|t| t.name == cell(r, 0)) {
                t.primary_key.clear();
                t.unique.clear();
            }
        }
        let names: Vec<String> = parents.rows.iter().map(|r| cell(r, 0)).collect();
        for t in &mut tables {
            t.foreign_keys.retain(|f| !names.contains(&f.references));
        }
    }
    if max_values > 0 {
        for t in &mut tables {
            for c in &mut t.columns {
                // A foreign key's values are another table's keys, not a code list.
                let is_fk = t.foreign_keys.iter().any(|f| f.columns.contains(&c.name));
                // Blank-padded and case-insensitive types compare equal to
                // text that differs from what the server prints.
                let exact = !matches!(
                    c.ty.to_lowercase().as_str(),
                    "character" | "char" | "bpchar" | "uuid" | "citext"
                );
                if Type::parse(&c.ty) != Type::Text || is_fk || !exact {
                    continue;
                }
                let r = db.query(&format!(
                    "SELECT DISTINCT {col} FROM {sch}.{tab} WHERE {col} IS NOT NULL ORDER BY 1 LIMIT {lim}",
                    col = ident(&c.name),
                    sch = ident(schema),
                    tab = ident(&t.name),
                    lim = max_values + 1,
                ))?;
                // A key-like column has as many values as rows: listing them says nothing.
                let is_key = t.primary_key.as_slice() == std::slice::from_ref(&c.name)
                    || t.unique
                        .iter()
                        .any(|u| u.as_slice() == std::slice::from_ref(&c.name));
                if r.rows.is_empty() || r.rows.len() > max_values || is_key {
                    continue;
                }
                // Few values over many rows looks like a code list; as many
                // values as rows (names, labels) does not.
                let total = db.query(&format!(
                    "SELECT COUNT(*) FROM {}.{}",
                    ident(schema),
                    ident(&t.name)
                ))?;
                let n: usize = total
                    .rows
                    .first()
                    .map(|row| cell(row, 0))
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                if r.rows.len() * 2 <= n {
                    c.values = Some(r.rows.iter().map(|row| cell(row, 0)).collect());
                }
            }
        }
    }
    Ok(CatalogDef {
        tables,
        relationships: Vec::new(),
    })
}

/// One row per constraint column:
/// table, constraint id, kind (`p`, `u`, `f`), column, referenced schema, table and column.
type ConstraintRows = Vec<[String; 7]>;

fn constraints_pg(db: &mut dyn Database, sch: &str) -> Result<ConstraintRows, String> {
    let r = db.query(&format!(
        "SELECT r.relname, c.oid::text, c.contype::text, a.attname, \
                COALESCE(fn.nspname, ''), COALESCE(fr.relname, ''), COALESCE(fa.attname, '') \
         FROM pg_catalog.pg_constraint c \
         JOIN pg_catalog.pg_class r ON r.oid = c.conrelid \
         JOIN pg_catalog.pg_namespace n ON n.oid = r.relnamespace \
         CROSS JOIN LATERAL unnest(c.conkey) WITH ORDINALITY AS k(attnum, ord) \
         JOIN pg_catalog.pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = k.attnum \
         LEFT JOIN pg_catalog.pg_class fr ON fr.oid = c.confrelid \
         LEFT JOIN pg_catalog.pg_namespace fn ON fn.oid = fr.relnamespace \
         LEFT JOIN pg_catalog.pg_attribute fa \
           ON fa.attrelid = c.confrelid AND fa.attnum = c.confkey[k.ord] \
         WHERE n.nspname = {sch} AND c.contype IN ('p', 'u', 'f') \
         ORDER BY r.relname, c.oid, k.ord"
    ))?;
    Ok(r.rows
        .iter()
        .map(|row| std::array::from_fn(|i| cell(row, i)))
        .collect())
}

fn constraints_info(db: &mut dyn Database, sch: &str) -> Result<ConstraintRows, String> {
    let keys = db.query(&format!(
        "SELECT tc.table_name, tc.constraint_name, tc.constraint_type, kcu.column_name \
         FROM information_schema.table_constraints tc \
         JOIN information_schema.key_column_usage kcu \
           ON kcu.constraint_name = tc.constraint_name AND kcu.table_schema = tc.table_schema \
          AND kcu.table_name = tc.table_name \
         WHERE tc.table_schema = {sch} AND tc.constraint_type IN ('PRIMARY KEY', 'UNIQUE') \
         ORDER BY tc.table_name, tc.constraint_name, kcu.ordinal_position"
    ))?;
    let mut out: ConstraintRows = keys
        .rows
        .iter()
        .map(|r| {
            let kind = if cell(r, 2) == "PRIMARY KEY" {
                "p"
            } else {
                "u"
            };
            [
                cell(r, 0),
                format!("k/{}/{}", cell(r, 0), cell(r, 1)),
                kind.to_string(),
                cell(r, 3),
                String::new(),
                String::new(),
                String::new(),
            ]
        })
        .collect();
    let fks = db.query(&format!(
        "SELECT kcu.table_name, kcu.constraint_name, kcu.column_name, \
                pk.table_schema, pk.table_name, pk.column_name \
         FROM information_schema.referential_constraints rc \
         JOIN information_schema.key_column_usage kcu \
           ON kcu.constraint_name = rc.constraint_name AND kcu.constraint_schema = rc.constraint_schema \
         JOIN information_schema.key_column_usage pk \
           ON pk.constraint_name = rc.unique_constraint_name \
          AND pk.constraint_schema = rc.unique_constraint_schema \
          AND pk.ordinal_position = kcu.position_in_unique_constraint \
         WHERE kcu.table_schema = {sch} \
         ORDER BY kcu.table_name, kcu.constraint_name, kcu.ordinal_position"
    ))?;
    // This view cannot say which table a constraint name belongs to: a name
    // used on two tables, or one whose target is not a single table, is left out.
    let mut owners: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut targets: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for r in &fks.rows {
        let (o, t) = (
            owners.entry(cell(r, 1)).or_default(),
            targets.entry(cell(r, 1)).or_default(),
        );
        if !o.contains(&cell(r, 0)) {
            o.push(cell(r, 0));
        }
        let target = format!("{}.{}", cell(r, 3), cell(r, 4));
        if !t.contains(&target) {
            t.push(target);
        }
    }
    for r in &fks.rows {
        let name = cell(r, 1);
        if owners[&name].len() == 1 && targets[&name].len() == 1 {
            out.push([
                cell(r, 0),
                format!("f/{name}"),
                "f".to_string(),
                cell(r, 2),
                cell(r, 3),
                cell(r, 4),
                cell(r, 5),
            ]);
        }
    }
    Ok(out)
}

fn apply_constraints(tables: &mut [TableDef], schema: &str, rows: &ConstraintRows) {
    let mut i = 0;
    while i < rows.len() {
        let first = &rows[i];
        let mut j = i;
        while j < rows.len() && rows[j][0] == first[0] && rows[j][1] == first[1] {
            j += 1;
        }
        let group = &rows[i..j];
        i = j;
        let known = |name: &str| tables.iter().any(|t| t.name == name);
        // A foreign key that leaves the schema names a table this catalog does not hold.
        let usable = first[2] != "f" || (first[4] == schema && known(&first[5]));
        let Some(t) = tables.iter_mut().find(|t| t.name == first[0]) else {
            continue;
        };
        let columns: Vec<String> = group.iter().map(|r| r[3].clone()).collect();
        match first[2].as_str() {
            "p" => t.primary_key = columns,
            "u" => t.unique.push(columns),
            "f" if usable => t.foreign_keys.push(ForeignKeyDef {
                columns,
                references: first[5].clone(),
                ref_columns: group.iter().map(|r| r[6].clone()).collect(),
                name: None,
                inverse: None,
            }),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(name: &str) -> TableDef {
        TableDef {
            name: name.to_string(),
            columns: Vec::new(),
            primary_key: Vec::new(),
            unique: Vec::new(),
            foreign_keys: Vec::new(),
        }
    }

    fn row(v: [&str; 7]) -> [String; 7] {
        v.map(str::to_string)
    }

    #[test]
    fn constraints_are_grouped_by_table_and_constraint() {
        let mut tables = vec![
            table("customers"),
            table("orders"),
            table("products"),
            table("reviews"),
        ];
        // Two foreign keys share a name on different tables; one key has two columns;
        // one foreign key leaves the schema.
        let rows = vec![
            row(["customers", "1", "p", "id", "", "", ""]),
            row(["orders", "2", "p", "id", "", "", ""]),
            row([
                "orders",
                "3",
                "f",
                "customer_id",
                "public",
                "customers",
                "id",
            ]),
            row(["orders", "4", "u", "a", "", "", ""]),
            row(["orders", "4", "u", "b", "", "", ""]),
            row(["orders", "5", "f", "shop", "sales", "customers", "id"]),
            row([
                "reviews",
                "6",
                "f",
                "product_id",
                "public",
                "products",
                "id",
            ]),
        ];
        apply_constraints(&mut tables, "public", &rows);
        assert_eq!(tables[1].primary_key, ["id"]);
        assert_eq!(tables[1].unique, [["a", "b"]]);
        assert_eq!(tables[1].foreign_keys.len(), 1);
        assert_eq!(tables[1].foreign_keys[0].references, "customers");
        assert_eq!(tables[3].foreign_keys[0].references, "products");
        assert_eq!(tables[3].foreign_keys[0].columns, ["product_id"]);
    }
}
