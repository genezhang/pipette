//! The schema a program is checked against: tables, keys, and named
//! relationships. Relationships are derived from foreign keys or declared;
//! their cardinality always comes from the keys, never from a declaration.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Int,
    Num,
    Text,
    Bool,
    Timestamp,
    Date,
    /// A time of day (`time`, without a time zone).
    Time,
    Interval,
    /// `json` / `jsonb`: read with `->` (json) and `->>` (text).
    Json,
    Unknown,
}

impl Type {
    pub fn parse(s: &str) -> Type {
        let l = s.to_lowercase();
        let base = l.split('(').next().unwrap_or("").trim();
        match base {
            "int" | "integer" | "bigint" | "smallint" | "int2" | "int4" | "int8" | "serial"
            | "bigserial" => Type::Int,
            "numeric" | "decimal" | "float" | "double" | "double precision" | "real" | "float4"
            | "float8" | "money" => Type::Num,
            "text" | "varchar" | "char" | "character varying" | "character" | "string" | "uuid" => {
                Type::Text
            }
            "bool" | "boolean" => Type::Bool,
            "timestamp"
            | "timestamptz"
            | "timestamp with time zone"
            | "timestamp without time zone"
            | "datetime" => Type::Timestamp,
            "date" => Type::Date,
            "time" | "time without time zone" => Type::Time,
            "interval" => Type::Interval,
            "json" | "jsonb" => Type::Json,
            _ => Type::Unknown,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Type::Int => "int",
            Type::Num => "numeric",
            Type::Text => "text",
            Type::Bool => "bool",
            Type::Timestamp => "timestamp",
            Type::Date => "date",
            Type::Time => "time",
            Type::Interval => "interval",
            Type::Json => "json",
            Type::Unknown => "unknown",
        }
    }

    pub fn is_numeric(self) -> bool {
        matches!(self, Type::Int | Type::Num)
    }

    pub fn is_temporal(self) -> bool {
        matches!(self, Type::Timestamp | Type::Date)
    }

    /// Whether two values of these types can be compared.
    pub fn comparable(self, other: Type) -> bool {
        // PostgreSQL has no `json = json`, and a json value compared with text keeps its
        // quotes: a field is compared after reading it with `->>`.
        if (self == Type::Json) != (other == Type::Json)
            || (self == Type::Json && other == Type::Json)
        {
            return self == Type::Unknown || other == Type::Unknown;
        }
        self == Type::Unknown
            || other == Type::Unknown
            || self == other
            || (self.is_numeric() && other.is_numeric())
            || (self.is_temporal() && other.is_temporal())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ColumnDef {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    /// As in SQL, a column is nullable unless declared otherwise.
    #[serde(default = "yes")]
    pub nullable: bool,
    /// The column's known values (low-cardinality columns), for literal grounding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
    /// A json / jsonb column's key paths, as a sample of its values showed them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json: Option<JsonShape>,
    /// `false`: a text column whose collation is nondeterministic (an ICU
    /// collation declared `deterministic = false`), under which texts that
    /// differ can be equal ('01' and '1' with numeric ordering). Left out, as
    /// PostgreSQL's collations are unless one is declared so: deterministic.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub deterministic: bool,
    /// A `timestamp without time zone` whose values are clock times in this
    /// zone rather than the catalog's `time_zone` (Odoo keeps UTC): it is read
    /// as the moment it names (`docs/design/time.md` TM-3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stored_in: Option<String>,
    /// A timestamp that stands for a date, written as midnight in this zone (a
    /// load that stores dates as midnight UTC): it is read as that date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_in: Option<String>,
    /// What a reader has to know about it, shown to the model by
    /// [`crate::describe()`] and read by nothing else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

fn yes() -> bool {
    true
}

fn is_true(b: &bool) -> bool {
    *b
}

/// The most values of a json column `pipette catalog` samples by default.
pub const JSON_SAMPLE_ROWS: usize = 2000;

fn is_false(b: &bool) -> bool {
    !*b
}

/// What a sample of a json column's values holds: every key path below the
/// top-level object (into objects only, not into arrays), with the JSON types
/// seen there. A sample: a key that only unsampled rows hold is not listed.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct JsonShape {
    /// Non-null values read.
    pub sampled: u64,
    pub paths: Vec<JsonPathDef>,
    /// The sample was cut off (keys below the depth limit, more nodes than the
    /// limit, or more distinct paths than the limit): key paths of at most this many
    /// keys are all listed, and a longer one may exist unlisted. 0: none is (keys
    /// that are data, such as dates; `paths` is then empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listed_depth: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct JsonPathDef {
    /// Keys from the column down: `["panel", "watts"]`.
    pub path: Vec<String>,
    /// JSON types seen at the path other than null: `number`, `string`, `boolean`,
    /// `object`, `array`.
    pub types: Vec<String>,
    /// A JSON null was seen there.
    #[serde(default, skip_serializing_if = "is_false")]
    pub null: bool,
    /// Some sampled value whose parent object exists lacks the key.
    #[serde(default, skip_serializing_if = "is_false")]
    pub missing: bool,
    /// Every string the path holds in the whole table, when it holds only
    /// strings and few distinct ones over many rows (as a text column's
    /// `values`): read from the table, not the sample, so it is the full list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
}

impl JsonShape {
    pub fn path(&self, keys: &[&str]) -> Option<&JsonPathDef> {
        self.paths
            .iter()
            .find(|p| p.path.len() == keys.len() && p.path.iter().zip(keys).all(|(a, b)| a == b))
    }

    /// Whether the shape says anything: a sample of no rows (an empty or all-null
    /// column) lists no path, and that is not evidence that a key is absent.
    pub fn known(&self) -> bool {
        self.sampled > 0
    }

    /// Whether the sample was cut off (see [`JsonShape::listed_depth`]).
    pub fn truncated(&self) -> bool {
        self.listed_depth.is_some()
    }
}

impl JsonPathDef {
    /// The one scalar type every non-null value at the path has, if any.
    pub fn scalar(&self) -> Option<&str> {
        match self.types.as_slice() {
            [t] if t == "number" || t == "string" || t == "boolean" => Some(t.as_str()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ForeignKeyDef {
    pub columns: Vec<String>,
    pub references: String,
    pub ref_columns: Vec<String>,
    /// Name of the to-one relationship; default: the column without `_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Name of the inverse relationship; default: this table's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inverse: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TableDef {
    pub name: String,
    pub columns: Vec<ColumnDef>,
    #[serde(default)]
    pub primary_key: Vec<String>,
    #[serde(default)]
    pub unique: Vec<Vec<String>>,
    #[serde(default)]
    pub foreign_keys: Vec<ForeignKeyDef>,
    /// As [`ColumnDef::description`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// What a word of the business means here (`docs/design/catalog_definitions.md`):
/// text for the model, which adapts the query. The compiler enforces none of
/// it, and a program cannot call it.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Definition {
    pub name: String,
    /// The meaning in one sentence.
    pub says: String,
    /// Words people use for it, which other definitions may share.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also_called: Vec<String>,
    /// A whole Pipette program that computes it, with `{D}` and the like for
    /// the values in `params`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipette: Option<String>,
    /// The same as a PostgreSQL query.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sql: Option<String>,
    /// Example values for each `{D}`, for checking the queries.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, Vec<String>>,
}

impl Definition {
    /// Its query in the language asked for.
    pub fn query(&self, sql: bool) -> Option<&str> {
        if sql {
            self.sql.as_deref()
        } else {
            self.pipette.as_deref()
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RelationshipDef {
    pub from: String,
    pub name: String,
    pub to: String,
    /// Pairs of `[from_column, to_column]`.
    pub on: Vec<[String; 2]>,
}

/// What a program need not say because the business settled it once
/// (`docs/design/default_settings.md`). A program can state something else.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    /// What a `take` that states no `ties:` does with rows that tie at the cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ties: Option<DefaultTies>,
    /// How an answer is written, as sentences for the model: "Amounts have two
    /// decimals." Shown by `describe`; the compiler does not act on them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub form: Vec<String>,
}

/// `break` is no default: which columns break a tie differs by table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DefaultTies {
    Keep,
}

/// A choice that many questions make and a program can leave unsaid, so that
/// its answer covers every side of it: which of the two shops, goods or
/// services (`docs/design/coverage_step.md`). `run --review` says so in the
/// text it adds; nothing is refused.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub name: String,
    /// What an answer that leaves it unsaid covers: "both goods and services".
    pub covers: String,
    /// The choice applies to a program that reads one of these tables...
    pub reads: Vec<String>,
    /// ... and one of these, where there are any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub and_reads: Vec<String>,
    /// `table.column`, or `table.*`: such a column states the choice as a
    /// condition, a group or part of a calculation, and where the program
    /// returns it. As the key of a join, or kept and not used, it says nothing.
    pub stated_by: Vec<String>,
    /// Such a column does so only where it is held to a value (`=`, `in`,
    /// `like`, `between`; not `!=`, which leaves all the rest).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub narrowed_by: Vec<String>,
}

impl Choice {
    /// Whether `column` of `table` is in `list`.
    fn names(list: &[String], table: &str, column: &str) -> bool {
        list.iter()
            .filter_map(|x| x.rsplit_once('.'))
            .any(|(t, c)| t == table && (c == "*" || c == column))
    }

    pub(crate) fn states(&self, (table, column): &(String, String)) -> bool {
        Choice::names(&self.stated_by, table, column)
    }

    pub(crate) fn narrows(&self, (table, column): &(String, String)) -> bool {
        Choice::names(&self.narrowed_by, table, column)
    }

    /// A misspelt name would make the note wrong without a word, so every table
    /// and column must be in the catalog.
    fn check(&self, tables: &[Table]) -> Result<(), String> {
        let bad = |what: String| Err(format!("catalog: choice '{}': {what}", self.name));
        if self.name.trim().is_empty() || self.covers.trim().is_empty() {
            return bad("needs a name and what it `covers`".to_string());
        }
        if self.reads.is_empty() || self.stated_by.is_empty() {
            return bad("needs `reads` (tables) and `stated_by` (columns)".to_string());
        }
        for t in self.reads.iter().chain(&self.and_reads) {
            if !tables.iter().any(|x| &x.name == t) {
                return bad(format!("there is no table '{t}'"));
            }
        }
        for x in self.stated_by.iter().chain(&self.narrowed_by) {
            let Some((t, c)) = x.rsplit_once('.') else {
                return bad(format!("'{x}' is not `table.column`"));
            };
            let Some(table) = tables.iter().find(|y| y.name == t) else {
                return bad(format!("there is no table '{t}' ('{x}')"));
            };
            if c != "*" && table.column(c).is_none() {
                return bad(format!("table '{t}' has no column '{c}'"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CatalogDef {
    /// Short paragraphs about the business, for the model.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub about: Vec<String>,
    /// The zone the business's days begin in, used by every program whoever
    /// asks (`docs/design/time.md` TM-3). Absent: the server's session zone,
    /// as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defaults: Option<Defaults>,
    /// See [`Choice`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
    pub tables: Vec<TableDef>,
    #[serde(default)]
    pub relationships: Vec<RelationshipDef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub definitions: Vec<Definition>,
}

/// What the compiler reads from a declared type: the type, whether it is a
/// `real` ([`Column::single`]), and whether it may hold instants
/// ([`Column::zoned`]).
fn type_reading(ty: &str) -> (Type, bool, bool) {
    let t = Type::parse(ty);
    let l = ty.to_lowercase();
    let single = matches!(l.split('(').next().unwrap_or("").trim(), "real" | "float4");
    let zoned = t == Type::Timestamp && !l.contains("without time zone");
    (t, single, zoned)
}

/// A zone name as PostgreSQL knows them (`America/Los_Angeles`, `UTC`,
/// `Etc/GMT+8`): only the characters such names use, so that it can be
/// written into SQL. Whether the server knows it is found when a program runs.
pub(crate) fn check_zone(z: &str) -> Result<(), String> {
    let ok = !z.is_empty()
        && z.len() <= 64
        && z.chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "/_+-".contains(ch))
        && z.chars().next().is_some_and(|ch| ch.is_ascii_alphabetic());
    if ok {
        Ok(())
    } else {
        Err(format!(
            "'{z}' is not a time zone name (such as 'America/Los_Angeles' or 'UTC')"
        ))
    }
}

/// How a program reads a column declared `stored_in` or `date_in`
/// (`docs/design/time.md` TM-3): SQL over the stored column, and the type
/// and zoning of what it gives. Neither declared: `None` and the column's own.
fn zone_reading(
    table: &str,
    c: &ColumnDef,
    ty: Type,
    zoned: bool,
    time_zone: Option<&str>,
) -> Result<(Option<String>, Type, bool), String> {
    // Read as declared below, from the type's spelling (`with_zone`); `zoned`
    // is what a column without a declaration keeps.
    let at = |what: &str| format!("catalog: column '{table}.{}': {what}", c.name);
    // Qualified: inside a correlated subquery a name the table lacks would
    // otherwise be an outer table's column.
    let col = format!(
        "{}.{}",
        crate::compile::qi(table),
        crate::compile::qi(&c.name)
    );
    // As the type is spelled: `zoned` also counts a bare `timestamp`, which
    // PostgreSQL reads as without time zone.
    let l = c.ty.to_lowercase();
    let with_zone = l.contains("timestamptz") || l.contains(" with time zone");
    match (&c.stored_in, &c.date_in) {
        (None, None) => Ok((None, ty, zoned)),
        (Some(_), Some(_)) => Err(at(
            "declares both stored_in and date_in; a column is one or the other",
        )),
        (Some(z), None) => {
            check_zone(z).map_err(|e| at(&format!("stored_in: {e}")))?;
            if ty != Type::Timestamp || with_zone {
                return Err(at(&format!(
                    "stored_in is for a `timestamp without time zone`, and this one is '{}' (a `timestamp with time zone` \
                     is a moment already)",
                    c.ty
                )));
            }
            if time_zone.is_none() {
                return Err(at(
                    "stored_in needs the catalog's time_zone, the zone the moment is then read in",
                ));
            }
            Ok((
                Some(format!(
                    "({col} AT TIME ZONE {})",
                    crate::compile::str_lit(z)
                )),
                Type::Timestamp,
                true,
            ))
        }
        (None, Some(z)) => {
            check_zone(z).map_err(|e| at(&format!("date_in: {e}")))?;
            if ty != Type::Timestamp {
                return Err(at(&format!(
                    "date_in is for a timestamp, and this one is '{}'",
                    c.ty
                )));
            }
            // A clock time is its own date wherever it was written; a moment
            // is the date it has in the zone that wrote it.
            let read = if with_zone {
                format!(
                    "CAST(({col} AT TIME ZONE {}) AS date)",
                    crate::compile::str_lit(z)
                )
            } else {
                format!("CAST({col} AS date)")
            };
            Ok((Some(read), Type::Date, false))
        }
    }
}

/// [`Column::read_in_sql`]. Unlike the reading a program gets, it does not lean
/// on the session's zone, which SQL text run elsewhere may not have.
fn read_in_sql(c: &ColumnDef, time_zone: Option<&str>) -> Option<String> {
    use crate::compile::{qi, str_lit};
    let (col, l) = (qi(&c.name), c.ty.to_lowercase());
    match (&c.stored_in, &c.date_in) {
        (Some(from), _) => Some(format!(
            "({col} AT TIME ZONE {} AT TIME ZONE {})",
            str_lit(from),
            str_lit(time_zone?)
        )),
        (None, Some(z)) if l.contains("timestamptz") || l.contains(" with time zone") => {
            Some(format!("CAST(({col} AT TIME ZONE {}) AS date)", str_lit(z)))
        }
        (None, Some(_)) => Some(format!("CAST({col} AS date)")),
        (None, None) => None,
    }
}

/// The old name of [`merge_from_server`], which refreshes more than json
/// structure.
#[deprecated(note = "renamed `merge_from_server`")]
pub fn merge_json_shapes(file: &mut serde_json::Value, live: &CatalogDef) -> Vec<String> {
    merge_from_server(file, live)
}

/// Refresh a catalog file's JSON with what `live` (a catalog read from a
/// server: [`crate::pg::introspect`], [`crate::pg::sample_json`]) says of the
/// same tables and columns, matched by name, and leave everything else in the
/// file as it was: descriptions, value lists and any other fields of its own.
/// What is refreshed is what the server decides and the compiler reads to
/// compare values, which a file kept by hand holds stale:
/// - a json column's structure (one the server gave none keeps the file's);
/// - whether its collation is deterministic (`"deterministic": false`
///   written, or removed);
/// - its type, where the server's reads otherwise (a `timestamp` that is now
///   `timestamp with time zone`, a `numeric` now `real`); one spelled
///   otherwise that reads the same (`int`, `integer`) is kept.
///
/// Returns what could not be matched and each type or collation changed, for
/// the caller to report.
pub fn merge_from_server(file: &mut serde_json::Value, live: &CatalogDef) -> Vec<String> {
    let mut notes = Vec::new();
    // The file's zone is a person's decision and stays; a file made before
    // there was one gets the server's, which is what its programs read in.
    if let (Some(obj), Some(z)) = (file.as_object_mut(), &live.time_zone) {
        match obj.get("time_zone").and_then(|v| v.as_str()) {
            None if !obj.contains_key("time_zone") => {
                obj.insert("time_zone".to_string(), z.clone().into());
                notes.push(format!(
                    "time_zone: the server's, '{z}', is written; change it if the business's days begin in another zone"
                ));
            }
            Some(f) if f != z => notes.push(format!(
                "time_zone: '{f}' in the file, '{z}' on the server: the file's is kept"
            )),
            _ => {}
        }
    }
    let Some(tables) = file.get_mut("tables").and_then(|t| t.as_array_mut()) else {
        notes.push("the file has no \"tables\" list".to_string());
        return notes;
    };
    for t in tables {
        let name = t
            .get("name")
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();
        let Some(lt) = live.tables.iter().find(|x| x.name == name) else {
            notes.push(format!("table '{name}' is not on the server"));
            continue;
        };
        let Some(cols) = t.get_mut("columns").and_then(|c| c.as_array_mut()) else {
            continue;
        };
        for c in cols {
            let cname = c
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("")
                .to_string();
            let Some(lc) = lt.columns.iter().find(|x| x.name == cname) else {
                notes.push(format!("column '{name}.{cname}' is not on the server"));
                continue;
            };
            let Some(obj) = c.as_object_mut() else {
                continue;
            };
            let ty = obj.get("type").and_then(|t| t.as_str()).map(str::to_string);
            if ty.as_deref().map(type_reading) != Some(type_reading(&lc.ty)) {
                notes.push(format!(
                    "column '{name}.{cname}': type '{}' in the file, '{}' on the server: the server's is written",
                    ty.as_deref().unwrap_or(""),
                    lc.ty
                ));
                obj.insert("type".to_string(), lc.ty.clone().into());
                // A column that now holds moments is no longer kept in a zone.
                let l = lc.ty.to_lowercase();
                if (l.contains("timestamptz") || l.contains(" with time zone"))
                    && obj.remove("stored_in").is_some()
                {
                    notes.push(format!(
                        "column '{name}.{cname}': stored_in removed, since a `timestamp with time zone` is a moment already"
                    ));
                }
            }
            let det = obj
                .get("deterministic")
                .and_then(|d| d.as_bool())
                .unwrap_or(true);
            if det != lc.deterministic {
                if lc.deterministic {
                    obj.remove("deterministic");
                    notes.push(format!(
                        "column '{name}.{cname}': its collation is deterministic on the server: \"deterministic\": false removed"
                    ));
                } else {
                    obj.insert("deterministic".to_string(), false.into());
                    notes.push(format!(
                        "column '{name}.{cname}': its collation is nondeterministic on the server: \"deterministic\": false written"
                    ));
                }
            }
            if Type::parse(&lc.ty) != Type::Json {
                continue;
            }
            match &lc.json {
                Some(shape) => {
                    if let Ok(v) = serde_json::to_value(shape) {
                        obj.insert("json".to_string(), v);
                    }
                }
                None => notes.push(format!(
                    "json column '{name}.{cname}': no structure read (no rows, or too many key paths)"
                )),
            }
        }
    }
    notes
}

#[derive(Debug, Clone)]
pub struct Column {
    pub name: String,
    pub ty: Type,
    pub nullable: bool,
    pub values: Option<Vec<String>>,
    /// Declared `real`: a single-precision value, which a decimal literal
    /// equals only when the literal is read at the same precision.
    pub single: bool,
    /// A timestamp column that may hold instants (`timestamp with time zone`,
    /// or a type that does not say `without time zone`): a local time compared
    /// with it is converted in the session's zone, where a time skipped or
    /// repeated by a daylight-saving change does not keep its order.
    pub zoned: bool,
    /// Its collation compares texts by their characters ([`ColumnDef::deterministic`]).
    pub deterministic: bool,
    /// A json column's sampled key paths; `None` when the catalog has none.
    pub json: Option<JsonShape>,
    /// How a program reads the stored value when that is not the column
    /// itself (`stored_in`, `date_in`): SQL over the table's own row, such as
    /// `("create_date" AT TIME ZONE 'UTC')`. `ty` and `zoned` are then the
    /// value's as read.
    pub read: Option<String>,
    /// As declared, for SQL text, which reads the stored value.
    pub stored_ty: Type,
    pub stored_zoned: bool,
    /// The type as the catalog spells it.
    pub declared: String,
    /// For a column with a `read`: the expression a model writing SQL uses for
    /// its day or month. It gives the business's clock time or the date itself,
    /// so it is right in any session's zone; a difference of two clock times is
    /// not the time elapsed when the clocks changed between them.
    pub read_in_sql: Option<String>,
    /// For a `stored_in` column: the moment it names, for elapsed time.
    pub moment_in_sql: Option<String>,
    /// See [`ColumnDef::description`].
    pub description: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Table {
    pub name: String,
    pub columns: Vec<Column>,
    pub primary_key: Vec<String>,
    /// Sets of non-null columns that identify a row (the primary key first).
    pub keys: Vec<Vec<String>>,
    /// Every unique column set, nullable ones included. A value matches at
    /// most one row through such a set (a null matches none), which is what a
    /// join needs; it does not identify every row, which a key must.
    pub uniques: Vec<Vec<String>>,
    /// See [`ColumnDef::description`].
    pub description: Option<String>,
}

impl Table {
    pub fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|c| c.name == name)
    }

    /// The table as a program reads it, named `alias`: the table itself, or,
    /// when a column is read another way ([`Column::read`]), a subquery that
    /// reads every column once, so that each later use sees the same value.
    pub fn from_sql(&self, alias: &str) -> String {
        use crate::compile::qi;
        let name = qi(&self.name);
        if self.columns.iter().all(|c| c.read.is_none()) {
            return if alias == self.name {
                name
            } else {
                format!("{name} AS {}", qi(alias))
            };
        }
        let cols: Vec<String> = self
            .columns
            .iter()
            .map(|c| match &c.read {
                Some(r) => format!("{r} AS {}", qi(&c.name)),
                None => format!("{name}.{}", qi(&c.name)),
            })
            .collect();
        format!("(SELECT {} FROM {name}) AS {}", cols.join(", "), qi(alias))
    }

    /// Do equal values in `cols` pick at most one row?
    fn at_most_one(&self, cols: &[String]) -> bool {
        self.keys
            .iter()
            .chain(&self.uniques)
            .any(|k| !k.is_empty() && k.iter().all(|c| cols.contains(c)))
    }
}

#[derive(Debug, Clone)]
pub struct Relationship {
    pub from: String,
    pub name: String,
    pub to: String,
    /// `(from_column, to_column)` pairs.
    pub pairs: Vec<(String, String)>,
    /// Each `from` row matches at most one `to` row (the `to` columns hold a key).
    pub to_one: bool,
    /// Each `to` row matches at most one `from` row.
    pub from_unique: bool,
    /// A foreign key read forwards: a `from` row whose link columns are not
    /// null always has its `to` row. Any other relationship may find none.
    pub total: bool,
}

#[derive(Debug, Clone)]
pub struct Catalog {
    /// See [`CatalogDef::about`].
    pub about: Vec<String>,
    pub definitions: Vec<Definition>,
    /// See [`CatalogDef::time_zone`].
    pub time_zone: Option<String>,
    /// See [`Defaults::ties`].
    pub default_ties: Option<DefaultTies>,
    /// See [`Defaults::form`].
    pub form: Vec<String>,
    /// See [`CatalogDef::choices`].
    pub choices: Vec<Choice>,
    pub tables: Vec<Table>,
    pub relationships: Vec<Relationship>,
}

impl Catalog {
    /// The catalog as SQL text sees it: every column as stored, since SQL
    /// written by a model reads the stored value (a column declared
    /// `stored_in` is the clock time it holds, not the moment).
    pub fn as_stored(&self) -> std::borrow::Cow<'_, Catalog> {
        if self
            .tables
            .iter()
            .flat_map(|t| &t.columns)
            .all(|c| c.read.is_none())
        {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut cat = self.clone();
        for c in cat.tables.iter_mut().flat_map(|t| t.columns.iter_mut()) {
            if c.read.take().is_some() {
                c.ty = c.stored_ty;
                c.zoned = c.stored_zoned;
            }
        }
        std::borrow::Cow::Owned(cat)
    }

    pub fn from_json(text: &str) -> Result<Catalog, String> {
        let def: CatalogDef = serde_json::from_str(text).map_err(|e| format!("catalog: {e}"))?;
        Catalog::from_def(def)
    }

    pub fn from_def(def: CatalogDef) -> Result<Catalog, String> {
        let mut tables = Vec::new();
        for t in &def.tables {
            if tables.iter().any(|x: &Table| x.name == t.name) {
                return Err(format!("catalog: table '{}' is defined twice", t.name));
            }
            let mut columns: Vec<Column> = t
                .columns
                .iter()
                .map(|c| {
                    let (ty, single, zoned) = type_reading(&c.ty);
                    let (read, read_ty, read_zoned) =
                        zone_reading(&t.name, c, ty, zoned, def.time_zone.as_deref())?;
                    Ok(Column {
                        name: c.name.clone(),
                        ty: read_ty,
                        nullable: c.nullable,
                        values: c.values.clone(),
                        single,
                        zoned: read_zoned,
                        deterministic: c.deterministic,
                        // Structure only means something on a json column.
                        json: c.json.clone().filter(|_| ty == Type::Json),
                        read,
                        stored_ty: ty,
                        stored_zoned: zoned,
                        declared: c.ty.clone(),
                        read_in_sql: read_in_sql(c, def.time_zone.as_deref()),
                        moment_in_sql: c.stored_in.as_ref().map(|z| {
                            let (col, z) =
                                (crate::compile::qi(&c.name), crate::compile::str_lit(z));
                            format!("({col} AT TIME ZONE {z})")
                        }),
                        description: c.description.clone(),
                    })
                })
                .collect::<Result<_, String>>()?;
            let all = t.primary_key.iter().chain(t.unique.iter().flatten());
            for name in all.chain(t.foreign_keys.iter().flat_map(|f| f.columns.iter())) {
                if !columns.iter().any(|c| &c.name == name) {
                    return Err(format!(
                        "catalog: table '{}' has no column '{name}'",
                        t.name
                    ));
                }
            }
            for c in &mut columns {
                if t.primary_key.contains(&c.name) {
                    c.nullable = false;
                }
            }
            let mut keys = Vec::new();
            if !t.primary_key.is_empty() {
                keys.push(t.primary_key.clone());
            }
            for u in &t.unique {
                // A unique constraint over a nullable column does not identify a row.
                let not_null = u
                    .iter()
                    .all(|n| columns.iter().any(|c| &c.name == n && !c.nullable));
                if not_null && !u.is_empty() {
                    keys.push(u.clone());
                }
            }
            tables.push(Table {
                name: t.name.clone(),
                columns,
                primary_key: t.primary_key.clone(),
                keys,
                uniques: t.unique.clone(),
                description: t.description.clone(),
            });
        }
        if let Some(z) = &def.time_zone {
            check_zone(z).map_err(|e| format!("catalog: time_zone: {e}"))?;
        }
        for (i, c) in def.choices.iter().enumerate() {
            c.check(&tables)?;
            if def.choices[..i].iter().any(|x| x.name == c.name) {
                return Err(format!("catalog: choice '{}' is defined twice", c.name));
            }
        }
        let mut cat = Catalog {
            about: def.about.clone(),
            definitions: def.definitions.clone(),
            time_zone: def.time_zone.clone(),
            default_ties: def.defaults.as_ref().and_then(|d| d.ties),
            form: def.defaults.iter().flat_map(|d| d.form.clone()).collect(),
            choices: def.choices.clone(),
            tables,
            relationships: Vec::new(),
        };

        // Foreign keys give a to-one relationship and its inverse.
        // (relationship, name of the forward relationship when the inverse name was defaulted)
        let mut pending: Vec<(Relationship, Option<String>)> = Vec::new();
        for t in &def.tables {
            // Names given in the catalog are kept; a derived name gives way.
            let mut used: std::collections::HashSet<String> = t
                .foreign_keys
                .iter()
                .filter_map(|f| f.name.clone())
                .collect();
            for fk in &t.foreign_keys {
                let parent = cat.table(&fk.references).ok_or_else(|| {
                    format!(
                        "catalog: '{}' references unknown table '{}'",
                        t.name, fk.references
                    )
                })?;
                if fk.columns.len() != fk.ref_columns.len() || fk.columns.is_empty() {
                    return Err(format!(
                        "catalog: a foreign key of '{}' has mismatched columns",
                        t.name
                    ));
                }
                for rc in &fk.ref_columns {
                    if parent.column(rc).is_none() {
                        return Err(format!(
                            "catalog: table '{}' has no column '{rc}'",
                            parent.name
                        ));
                    }
                }
                let default = |fk: &ForeignKeyDef| match fk.columns.as_slice() {
                    [c] if c.len() > 3 && c.ends_with("_id") => c[..c.len() - 3].to_string(),
                    _ => fk.references.clone(),
                };
                // Two unnamed foreign keys that would get one name (`owneruserid`
                // and `lasteditoruserid`, both to `users`) are named by their columns.
                let clash = fk.name.is_none()
                    && t.foreign_keys
                        .iter()
                        .filter(|o| o.name.is_none() && default(o) == default(fk))
                        .count()
                        > 1;
                let forward = match (&fk.name, clash) {
                    (Some(n), _) => n.clone(),
                    (None, false) => default(fk),
                    (None, true) => {
                        let joined = fk.columns.join("_");
                        let short = joined
                            .strip_suffix("_id")
                            .or_else(|| joined.strip_suffix("id"))
                            .filter(|s| s.len() > 2 && t.columns.iter().all(|c| c.name != *s))
                            .map(str::to_string);
                        short.unwrap_or_else(|| format!("{joined}_ref"))
                    }
                };
                let mut forward = forward;
                if fk.name.is_none() {
                    while !used.insert(forward.clone()) {
                        forward.push_str("_ref");
                    }
                }
                let pairs: Vec<(String, String)> = fk
                    .columns
                    .iter()
                    .cloned()
                    .zip(fk.ref_columns.iter().cloned())
                    .collect();
                let mut fwd = cat.make(&t.name, &forward, &fk.references, pairs.clone())?;
                fwd.total = true;
                pending.push((fwd, None));
                let back: Vec<(String, String)> = pairs.into_iter().map(|(a, b)| (b, a)).collect();
                let inverse = fk.inverse.clone().unwrap_or_else(|| t.name.clone());
                let r = cat.make(&fk.references, &inverse, &t.name, back)?;
                pending.push((
                    r,
                    if fk.inverse.is_none() {
                        Some(forward)
                    } else {
                        None
                    },
                ));
            }
        }
        for (mut r, forward) in pending.clone() {
            if let Some(forward) = forward {
                // Two foreign keys from one table to another: tell their inverses apart.
                let clash = pending
                    .iter()
                    .filter(|(o, f)| f.is_some() && o.from == r.from && o.name == r.name)
                    .count()
                    > 1;
                // Or the same table has a foreign key of its own by that name
                // (`usr.acct_id -> acct` and `acct.usr_id -> usr`).
                let taken = pending
                    .iter()
                    .any(|(o, f)| f.is_none() && o.from == r.from && o.name == r.name);
                // A table's own name for the rows that point back at it
                // (`categories` for a category's children) would read as the
                // row itself: `categories.products`.
                if clash || taken || r.from == r.to {
                    r.name = format!("{}_by_{forward}", r.name);
                }
            }
            cat.add(r)?;
        }
        for d in &def.relationships {
            let pairs = d.on.iter().map(|p| (p[0].clone(), p[1].clone())).collect();
            let r = cat.make(&d.from, &d.name, &d.to, pairs)?;
            cat.add(r)?;
        }
        Ok(cat)
    }

    fn make(
        &self,
        from: &str,
        name: &str,
        to: &str,
        pairs: Vec<(String, String)>,
    ) -> Result<Relationship, String> {
        let ft = self
            .table(from)
            .ok_or_else(|| format!("catalog: unknown table '{from}'"))?;
        let tt = self
            .table(to)
            .ok_or_else(|| format!("catalog: unknown table '{to}'"))?;
        for (fc, tc) in &pairs {
            if ft.column(fc).is_none() {
                return Err(format!("catalog: table '{from}' has no column '{fc}'"));
            }
            if tt.column(tc).is_none() {
                return Err(format!("catalog: table '{to}' has no column '{tc}'"));
            }
        }
        let from_cols: Vec<String> = pairs.iter().map(|p| p.0.clone()).collect();
        let to_cols: Vec<String> = pairs.iter().map(|p| p.1.clone()).collect();
        Ok(Relationship {
            from: from.to_string(),
            name: name.to_string(),
            to: to.to_string(),
            pairs,
            to_one: tt.at_most_one(&to_cols),
            from_unique: ft.at_most_one(&from_cols),
            total: false,
        })
    }

    fn add(&mut self, r: Relationship) -> Result<(), String> {
        if self.relationship(&r.from, &r.name).is_some() {
            return Err(format!(
                "catalog: table '{}' has two relationships named '{}'; name them in the foreign keys",
                r.from, r.name
            ));
        }
        self.relationships.push(r);
        Ok(())
    }

    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|t| t.name == name)
    }

    pub fn relationship(&self, from: &str, name: &str) -> Option<&Relationship> {
        self.relationships
            .iter()
            .find(|r| r.from == from && r.name == name)
    }

    pub fn relationships_from(&self, from: &str) -> impl Iterator<Item = &Relationship> {
        let from = from.to_string();
        self.relationships.iter().filter(move |r| r.from == from)
    }
}
