//! Pipette: a query language written by AI agents ("the Smart Query Language").
//!
//! This crate is the first implementation of the Ph1 subset of the design in
//! `docs/design/pipette.md`: it parses a Pipette program, checks it against a
//! catalog (tables, keys, named relationships), and translates it to
//! PG-dialect SQL. Nothing here executes a query.
//!
//! ```
//! use pipette::{compile, Catalog, Options};
//!
//! let catalog = Catalog::from_json(r#"{"tables": [
//!   {"name": "customer", "primary_key": ["id"], "columns": [
//!     {"name": "id", "type": "int"}, {"name": "region", "type": "text", "nullable": false}]},
//!   {"name": "orders", "primary_key": ["id"], "columns": [
//!     {"name": "id", "type": "int"},
//!     {"name": "customer_id", "type": "int", "nullable": false},
//!     {"name": "total", "type": "numeric", "nullable": false}],
//!    "foreign_keys": [{"columns": ["customer_id"], "references": "customer", "ref_columns": ["id"]}]}
//! ]}"#).unwrap();
//!
//! let out = compile(
//!     "orders | join customer | group customer.region : revenue = sum(total)",
//!     &catalog,
//!     &Options::default(),
//! );
//! assert!(out.errors().is_empty());
//! assert!(out.sql.unwrap().contains("GROUP BY customer.region"));
//! ```

pub mod ast;
pub mod catalog;
mod compare;
mod compile;
mod day;
pub mod describe;
pub mod diag;
mod lexer;
pub mod parser;
#[cfg(feature = "runner")]
pub mod pg;
mod prove;
mod rerun;
mod review;
pub mod run;
mod sqlcheck;
mod sqlsaid;

pub use catalog::Catalog;
pub use compare::{compare, compare_queries, Answer, Comparison, QueryComparison};
pub use compile::{
    compile, BranchOutput, ForkOutput, InAnswer, Kept, Options, OutColumn, Output, Probe, ProbeCase,
};
pub use describe::describe;
pub use diag::{Diagnostic, Severity};
pub use review::{review_text, REVIEW_ROWS};
pub use run::{run, run_sql, Database, QueryResult, Review, RunOptions, RunOutput};
pub use sqlcheck::check_sql;
