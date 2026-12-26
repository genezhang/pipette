//! Fixes from the analysis of evaluation runs where a model writing Pipette lost to
//! one writing SQL: answers that were silently wrong, programs that ran too long,
//! and diagnostics that pointed the wrong way. The catalog is small and made up;
//! each test names the shape of program that went wrong.

use pipette::{compile, Catalog, Diagnostic, Options, Output};

const CATALOG: &str = r#"{
  "tables": [
    {"name": "event", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "name", "type": "text", "nullable": false},
      {"name": "held_on", "type": "date", "nullable": false}]},
    {"name": "budget", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "event_id", "type": "int", "nullable": false},
      {"name": "category", "type": "text", "nullable": false},
      {"name": "spent", "type": "numeric", "nullable": false}],
     "foreign_keys": [{"columns": ["event_id"], "references": "event", "ref_columns": ["id"]}]},
    {"name": "expense", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "budget_id", "type": "int", "nullable": false},
      {"name": "description", "type": "text", "nullable": false},
      {"name": "cost", "type": "numeric", "nullable": false}],
     "foreign_keys": [{"columns": ["budget_id"], "references": "budget", "ref_columns": ["id"]}]},
    {"name": "category", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "name", "type": "text", "nullable": false},
      {"name": "note", "type": "text"}]},
    {"name": "product", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "name", "type": "text", "nullable": false},
      {"name": "category_id", "type": "int"},
      {"name": "maker", "type": "text"}],
     "foreign_keys": [{"columns": ["category_id"], "references": "category", "ref_columns": ["id"]}]},
    {"name": "order_items", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "product_id", "type": "int", "nullable": false},
      {"name": "qty", "type": "int", "nullable": false},
      {"name": "price", "type": "numeric", "nullable": false}],
     "foreign_keys": [{"columns": ["product_id"], "references": "product", "ref_columns": ["id"]}]},
    {"name": "league", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "name", "type": "text", "nullable": false}]},
    {"name": "team", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "long_name", "type": "text", "nullable": false},
      {"name": "league_id", "type": "int", "nullable": false}],
     "foreign_keys": [{"columns": ["league_id"], "references": "league", "ref_columns": ["id"]}]},
    {"name": "team_attributes", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "team_api_id", "type": "int", "nullable": false},
      {"name": "home_team_id", "type": "int"},
      {"name": "speed", "type": "int", "nullable": false}],
     "foreign_keys": [
       {"columns": ["team_api_id"], "references": "team", "ref_columns": ["id"]}]},
    {"name": "fixture", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "home_id", "type": "int", "nullable": false},
      {"name": "away_id", "type": "int", "nullable": false}],
     "foreign_keys": [
       {"columns": ["home_id"], "references": "team", "ref_columns": ["id"]},
       {"columns": ["away_id"], "references": "team", "ref_columns": ["id"]}]},
    {"name": "employees", "primary_key": ["employee_id"], "columns": [
      {"name": "employee_id", "type": "int"},
      {"name": "name", "type": "text", "nullable": false},
      {"name": "manager_id", "type": "int"}],
     "foreign_keys": [{"columns": ["manager_id"], "references": "employees", "ref_columns": ["employee_id"],
                       "name": "manager"}]},
    {"name": "patient", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "sex", "type": "text", "nullable": false}]},
    {"name": "lab", "columns": [
      {"name": "id", "type": "int", "nullable": false},
      {"name": "ua", "type": "numeric", "nullable": false}],
     "foreign_keys": [{"columns": ["id"], "references": "patient", "ref_columns": ["id"], "name": "patient"}]},
    {"name": "exam", "columns": [
      {"name": "id", "type": "int", "nullable": false},
      {"name": "igg", "type": "numeric", "nullable": false}],
     "foreign_keys": [{"columns": ["id"], "references": "patient", "ref_columns": ["id"], "name": "patient"}]},
    {"name": "district", "primary_key": ["district_id"], "columns": [
      {"name": "district_id", "type": "int"}]},
    {"name": "client", "primary_key": ["client_id"], "columns": [
      {"name": "client_id", "type": "int"},
      {"name": "district_id", "type": "int", "nullable": false},
      {"name": "gender", "type": "text", "nullable": false}],
     "foreign_keys": [{"columns": ["district_id"], "references": "district", "ref_columns": ["district_id"]}]},
    {"name": "account", "primary_key": ["account_id"], "columns": [
      {"name": "account_id", "type": "int"},
      {"name": "district_id", "type": "int", "nullable": false}],
     "foreign_keys": [{"columns": ["district_id"], "references": "district", "ref_columns": ["district_id"]}]},
    {"name": "disp", "primary_key": ["disp_id"], "columns": [
      {"name": "disp_id", "type": "int"},
      {"name": "client_id", "type": "int", "nullable": false},
      {"name": "account_id", "type": "int", "nullable": false}],
     "foreign_keys": [
       {"columns": ["client_id"], "references": "client", "ref_columns": ["client_id"]},
       {"columns": ["account_id"], "references": "account", "ref_columns": ["account_id"]}]},
    {"name": "loan", "primary_key": ["loan_id"], "columns": [
      {"name": "loan_id", "type": "int"},
      {"name": "account_id", "type": "int", "nullable": false},
      {"name": "amount", "type": "int", "nullable": false}],
     "foreign_keys": [{"columns": ["account_id"], "references": "account", "ref_columns": ["account_id"]}]},
    {"name": "users", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "name", "type": "text", "nullable": false}]},
    {"name": "badges", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "userid", "type": "int"},
      {"name": "points", "type": "int"},
      {"name": "earned", "type": "timestamp", "nullable": false},
      {"name": "label", "type": "text", "nullable": false}],
     "foreign_keys": [{"columns": ["userid"], "references": "users", "ref_columns": ["id"], "name": "user"}]},
    {"name": "comments", "primary_key": ["id"], "columns": [
      {"name": "id", "type": "int"},
      {"name": "body", "type": "text", "nullable": false},
      {"name": "posted", "type": "timestamp", "nullable": false},
      {"name": "day", "type": "date", "nullable": false},
      {"name": "at", "type": "time", "nullable": false}]}
  ]
}"#;

fn catalog() -> Catalog {
    Catalog::from_json(CATALOG).expect("catalog")
}

fn run(src: &str) -> Output {
    compile(src, &catalog(), &Options::default())
}

fn sql(src: &str) -> String {
    let out = run(src);
    assert!(
        out.errors().is_empty(),
        "unexpected errors for {src:?}: {:#?}",
        out.diagnostics
    );
    out.sql.expect("sql").replace('\n', " ")
}

/// The one error a program gets.
fn error(src: &str) -> Diagnostic {
    let out = run(src);
    let errs: Vec<&Diagnostic> = out.errors();
    assert!(!errs.is_empty(), "expected an error for {src:?}");
    errs[0].clone()
}

fn says(d: &Diagnostic, text: &str) -> bool {
    d.message.contains(text)
        || d.fixes.iter().any(|f| f.contains(text))
        || d.candidates.iter().any(|c| c.contains(text))
}

// ---- 1. a sub-pipeline over a table that is not a relationship of the row ----

#[test]
fn has_over_an_unrelated_table_is_an_error_that_names_the_path() {
    // `event` has no relationship `expense`: this read every expense, so the
    // test was true for every event that had any expense at all.
    let d = error("event | filter has(expense | filter description = 'Pizza') | keep name");
    assert_eq!(d.kind, "unrelated_source", "{d:#?}");
    assert!(says(&d, "budget.expense"), "{d:#?}");
    assert!(says(&d, "has(budget | filter has(expense"), "{d:#?}");
    let d = error("event | filter lacks(expense) | keep name");
    assert_eq!(d.kind, "unrelated_source", "{d:#?}");
}

#[test]
fn the_paths_suggested_for_an_unrelated_table_compile_to_correlated_sql() {
    let a = sql("event | filter has(budget.expense | filter description = 'Pizza') | keep name");
    let b = sql(
        "event | filter has(budget | filter has(expense | filter description = 'Pizza')) | keep name",
    );
    for s in [&a, &b] {
        assert!(s.contains("budget.event_id = event.id"), "{s}");
        assert!(s.contains("= budget.id"), "{s}");
    }
}

#[test]
fn a_table_correlated_by_the_program_itself_is_still_accepted() {
    // The enclosing row is named inside, so the test is per row. (`team` has two
    // relationships to `fixture`, neither named `fixture`.)
    let s = sql("team | filter has(fixture as f | filter f.home_id = team.id) | keep long_name");
    assert!(s.contains("f.home_id = team.id"), "{s}");
}

#[test]
fn an_aggregate_over_an_unrelated_table_pipeline_is_an_error_too() {
    let d = error("event | derive n = count(expense | filter cost > 5) | keep name, n");
    assert_eq!(d.kind, "unrelated_source", "{d:#?}");
    assert!(says(&d, "budget.expense"), "{d:#?}");
    // One value over the whole table, on purpose, is a scalar: that comes first.
    assert!(d.fixes[0].contains("scalar(expense | "), "{d:#?}");
    sql(
        "event | derive n = scalar(expense | filter cost > 5 | group : n = count()) | keep name, n",
    );
}

#[test]
fn a_table_reachable_by_no_path_gets_the_error_without_a_path() {
    let d = error("event | filter has(team) | keep name");
    assert_eq!(d.kind, "unrelated_source", "{d:#?}");
    assert!(!says(&d, "budget"), "{d:#?}");
}

#[test]
fn scalar_and_in_still_read_the_whole_table() {
    // A sub-query in SQL reads the table, and so do these.
    sql("event | filter id in (budget | keep event_id) | keep name");
    sql("event | derive m = scalar(expense | group : m = max(cost)) | keep name, m");
}

// ---- 2. a group key reached through a link that can be missing --------------

fn probes(src: &str) -> Vec<(String, String, String)> {
    let out = run(src);
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    out.probes
        .iter()
        .filter(|p| p.kind != "value_spelling")
        .map(|p| (p.kind.clone(), p.on_hit.clone(), p.message.clone()))
        .collect()
}

#[test]
fn a_group_key_through_a_missing_link_drops_those_rows_as_a_join_would() {
    // A product with no category had a group of its own (category null); an
    // inner join, which is what SQL writers use, leaves it out.
    let s = sql("product | group category.name : n = count()");
    assert_eq!(
        s,
        "SELECT category.name, COUNT(*) AS n FROM product \
         LEFT JOIN category AS category ON product.category_id = category.id \
         WHERE category.id IS NOT NULL GROUP BY category.name"
    );
    // How many rows that left out is reported, not failed.
    let p = probes("product | group category.name : n = count()");
    assert_eq!(p.len(), 1, "{p:?}");
    assert_eq!(
        (p[0].0.as_str(), p[0].1.as_str()),
        ("null_policy", "observe")
    );
    assert!(p[0].2.contains("no category"), "{p:?}");
    assert!(p[0].2.contains("nulls: group"), "{p:?}");
    let out = run("product | group category.name : n = count()");
    assert!(!out.columns[0].nullable, "{:?}", out.columns);
}

#[test]
fn nulls_group_keeps_the_rows_with_a_missing_link_as_a_group() {
    let s = sql("product | group category.name nulls: group : n = count()");
    assert!(!s.contains("IS NOT NULL"), "{s}");
    let p = probes("product | group category.name nulls: group : n = count()");
    assert_eq!(p.len(), 1, "{p:?}");
    assert!(p[0].2.contains("nulls: group"), "{p:?}");
}

#[test]
fn a_nullable_column_as_a_group_key_keeps_sqls_null_group() {
    let s = sql("product | group maker : n = count()");
    assert!(!s.contains("WHERE"), "{s}");
    let p = probes("product | group maker : n = count()");
    assert_eq!(
        (p[0].0.as_str(), p[0].1.as_str()),
        ("null_effect", "fail"),
        "{p:?}"
    );
}

#[test]
fn a_nullable_column_behind_a_missing_link_is_checked_after_the_drop() {
    // Rows with no category go; a category with no note is still a null key.
    let out = run("product | group category.note : n = count()");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    let s = out.sql.unwrap().replace('\n', " ");
    assert!(s.contains("WHERE category.id IS NOT NULL"), "{s}");
    let fail = out
        .probes
        .iter()
        .find(|p| p.on_hit == "fail")
        .expect("probe");
    assert_eq!(fail.kind, "null_effect");
    assert!(
        fail.sql.contains("WHERE category.id IS NOT NULL"),
        "{}",
        fail.sql
    );
    let obs = out
        .probes
        .iter()
        .find(|p| p.on_hit == "observe")
        .expect("probe");
    assert!(
        !obs.sql.contains("WHERE category.id IS NOT NULL"),
        "{}",
        obs.sql
    );
}

#[test]
fn two_hops_drop_rows_missing_either_link_and_a_total_link_drops_none() {
    let s = sql("order_items | group product.category.name : n = count()");
    assert!(s.contains("WHERE category.id IS NOT NULL"), "{s}");
    // Every order item has its product.
    let s = sql("order_items | group product.name : n = count()");
    assert!(!s.contains("WHERE"), "{s}");
    assert!(probes("order_items | group product.name : n = count()").is_empty());
}

#[test]
fn nulls_drop_on_a_linked_key_is_unchanged() {
    let s = sql("product | group category.name nulls: drop : n = count()");
    assert!(s.contains("WHERE category.name IS NOT NULL"), "{s}");
}

// ---- 4. a per-row aggregate over a relationship is a join, not a subquery per row

#[test]
fn a_per_row_count_is_a_left_join_onto_a_grouped_subquery() {
    // The correlated form ran the subquery once per user, 98 s with no index on
    // the foreign key when the count was a sort key.
    let s = sql("users | derive n = count(badges) | take 1 by n desc ties: break(id) | keep name");
    assert_eq!(
        s,
        "SELECT users.name FROM users \
         LEFT JOIN (SELECT badges.userid AS k0, COUNT(*) AS v FROM badges GROUP BY badges.userid) \
         AS badges_agg ON badges_agg.k0 = users.id \
         ORDER BY COALESCE(badges_agg.v, 0) DESC, users.id LIMIT 1"
    );
    // The probes read the same block, join included.
    let out =
        run("users | derive n = count(badges) | take 1 by n desc ties: break(id) | keep name");
    assert!(!out.probes.is_empty());
    for p in &out.probes {
        assert!(
            p.sql.contains("LEFT JOIN (SELECT badges.userid"),
            "{}",
            p.sql
        );
    }
}

#[test]
fn sum_min_max_avg_stay_null_with_no_related_rows_and_count_is_zero() {
    let out = run("users | derive n = count(badges), s = sum(badges.points) nulls: skip, m = max(badges.earned) | keep name, n, s, m");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    let s = out.sql.unwrap().replace('\n', " ");
    assert!(s.contains("COALESCE(badges_agg.v, 0) AS n"), "{s}");
    assert!(s.contains("badges_agg_2.v AS s"), "{s}");
    assert!(s.contains("badges_agg_3.v AS m"), "{s}");
    assert!(s.contains("SUM(badges_2.points) AS v"), "{s}");
    let nullable: Vec<bool> = out.columns.iter().map(|c| c.nullable).collect();
    assert_eq!(nullable, [false, false, true, true]);
}

#[test]
fn a_condition_and_two_hops_go_inside_the_grouped_subquery() {
    let s = sql(
        "event | derive c = sum(budget.expense.cost) where cost > 5 | filter c > 10 | keep name",
    );
    assert_eq!(
        s,
        "SELECT event.name FROM event \
         LEFT JOIN (SELECT budget.event_id AS k0, SUM(expense.cost) AS v FROM budget \
         JOIN expense ON expense.budget_id = budget.id WHERE expense.cost > 5 \
         GROUP BY budget.event_id) AS expense_agg ON expense_agg.k0 = event.id \
         WHERE expense_agg.v > 10"
    );
    let s = sql("users | filter count(badges) > 2 | keep name");
    assert!(s.contains("WHERE COALESCE(badges_agg.v, 0) > 2"), "{s}");
}

#[test]
fn a_per_row_aggregate_stays_correlated_where_a_join_would_change_it() {
    // The condition reads the enclosing row: no one grouping serves every row.
    let s = sql("users | derive n = count(badges where points > users.id) | keep name, n");
    assert!(
        s.contains("(SELECT COUNT(*) FROM badges WHERE badges.userid = users.id AND badges.points > users.id)"),
        "{s}"
    );
    // A pipeline may take or group its rows.
    let s = sql("users | derive n = count(badges | filter points > 1) | keep name, n");
    assert!(
        s.contains("(SELECT COUNT(*) FROM badges WHERE badges.userid = users.id"),
        "{s}"
    );
    // Inside a sub-pipeline, which runs per row of the enclosing one.
    let s = sql("event | filter has(budget | filter count(expense) > 2) | keep name");
    assert!(
        s.contains("(SELECT COUNT(*) FROM expense WHERE expense.budget_id = budget.id)"),
        "{s}"
    );
    // After a sort the computed column is added to the same SELECT.
    let s = sql("users | take 3 by name ties: break(id) | keep name, count(badges) as n");
    assert!(
        s.contains("(SELECT COUNT(*) FROM badges WHERE badges.userid = users.id)"),
        "{s}"
    );
}

// ---- 5. a sort after `keep` reads the columns the keep dropped ----------------

#[test]
fn a_sort_after_keep_orders_by_a_dropped_column_without_returning_it() {
    let out = run("budget | keep category | sort spent desc");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert_eq!(
        out.sql.unwrap().replace('\n', " "),
        "SELECT budget.category FROM budget ORDER BY budget.spent DESC"
    );
    let names: Vec<&str> = out.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["category"]);
    // A take's order and tie-break too, and a relationship of a dropped link.
    let s = sql("budget | keep category | take 2 by spent desc ties: break(id)");
    assert_eq!(
        s,
        "SELECT budget.category FROM budget ORDER BY budget.spent DESC, budget.id LIMIT 2"
    );
    let s = sql("budget | keep category | sort event.name");
    assert!(s.ends_with("WHERE event.id = budget.event_id)"), "{s}");
    assert!(s.starts_with("SELECT budget.category FROM budget"), "{s}");
}

#[test]
fn a_kept_name_wins_over_a_dropped_one_and_only_a_sort_or_take_sees_them() {
    // `spent` is now the kept column (category renamed).
    let s = sql("budget | keep category as spent | sort spent");
    assert!(s.ends_with("ORDER BY budget.category"), "{s}");
    let out = run("budget | keep category | filter spent > 1");
    assert_eq!(out.errors()[0].kind, "unknown_column");
    let out = run("budget | keep category | derive x = 1 | sort spent");
    assert!(out.errors().iter().any(|d| d.kind == "unknown_column"));
}

// ---- 6. a direction in `ties: break(...)` -------------------------------------

#[test]
fn a_tie_break_column_takes_a_direction() {
    assert_eq!(
        sql("order_items | take 3 by price desc ties: break(id desc) | keep id"),
        "SELECT order_items.id FROM order_items ORDER BY order_items.price DESC, order_items.id DESC LIMIT 3"
    );
    assert_eq!(
        sql("order_items | take 3 by price desc ties: break(id asc) | keep id"),
        "SELECT order_items.id FROM order_items ORDER BY order_items.price DESC, order_items.id LIMIT 3"
    );
    // A nullable column, descending, puts its nulls last as a sort key does.
    let s = sql("badges | take 2 by earned ties: break(points desc, id) | keep id");
    assert!(
        s.ends_with("ORDER BY badges.earned, badges.points DESC NULLS LAST, badges.id LIMIT 2"),
        "{s}"
    );
}

// ---- 7. times of day -----------------------------------------------------------

#[test]
fn a_time_literal_and_a_date_plus_a_time_is_a_timestamp() {
    let s = sql("comments | filter posted = date '2010-07-19' + time '19:16:14' | keep id");
    assert!(
        s.ends_with("WHERE comments.posted = DATE '2010-07-19' + TIME '19:16:14'"),
        "{s}"
    );
    let out = run("comments | derive ts = day + at, d = at - time '12:00', later = at + 2h | keep ts, d, later");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    let tys: Vec<&str> = out.columns.iter().map(|c| c.ty.as_str()).collect();
    assert_eq!(tys, ["timestamp", "interval", "time"]);
    let s = sql("comments | filter at > time '12:00' and at < '18:30' | keep id");
    assert!(s.contains("comments.at > TIME '12:00'"), "{s}");
    let out = run("comments | derive t = cast('10:00' as time) | keep t");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert_eq!(out.columns[0].ty, "time");
}

#[test]
fn a_time_is_not_a_date() {
    assert_eq!(
        error("comments | filter at = date '2020-01-01' | keep id").kind,
        "type_mismatch"
    );
    assert_eq!(
        error("comments | filter at > time 'noon' | keep id").kind,
        "bad_literal"
    );
    assert_eq!(
        error("comments | derive x = posted + at | keep x").kind,
        "type_mismatch"
    );
}

// ---- 8. diagnostics that pointed the wrong way ---------------------------------

#[test]
fn an_unverifiable_cardinality_offers_many_to_many_and_the_relationship_path() {
    let d = error("lab | join exam as e on lab.id = e.id expect one_to_many | keep e.igg");
    assert_eq!(d.kind, "unverifiable_cardinality");
    assert!(says(&d, "expect many_to_many"), "{d:#?}");
    assert!(says(&d, "join patient | join patient.exam"), "{d:#?}");
    // Both suggestions compile.
    sql("lab | join exam as e on lab.id = e.id expect many_to_many | keep e.igg");
    sql("lab | join patient | join patient.exam | keep exam.igg");
}

#[test]
fn a_dotted_path_may_name_the_table_when_one_relationship_leads_there() {
    // The relationship is `team_api` (from team_api_id); the model wrote the table.
    let a = sql("team_attributes | filter team.long_name = 'Hull City' | keep speed");
    let b = sql("team_attributes | filter team_api.long_name = 'Hull City' | keep speed");
    assert_eq!(a, b);
    // Two relationships lead to `team`: name one.
    let d = error("fixture | filter team.long_name = 'Hull City' | keep id");
    assert_eq!(d.kind, "ambiguous_relationship", "{d:#?}");
    assert!(says(&d, "home") && says(&d, "away"), "{d:#?}");
}

#[test]
fn an_unknown_column_suggests_the_relationships_that_reach_it() {
    // `event` is two to-one hops away: the full path is the value.
    let d = error("expense | filter event.name = 'x' | keep id");
    assert_eq!(d.kind, "unknown_column");
    assert!(says(&d, "budget.event.name"), "{d:#?}");
    // Through a to-many hop, the path is not one value: has(...) or a join.
    let d = error("event | filter expense.cost > 5 | keep name");
    assert!(says(&d, "budget.expense.cost"), "{d:#?}");
    assert!(says(&d, "has(budget"), "{d:#?}");
    // And a relationship of the row is among the candidates of a misspelling.
    let d = error("budget | filter evnt.name = 'x' | keep id");
    assert!(d.candidates.iter().any(|c| c == "event"), "{d:#?}");
}

#[test]
fn a_to_many_path_in_keep_suggests_joining_it() {
    let d = error("event | keep name, budget.category");
    assert_eq!(d.kind, "to_many_path");
    assert!(says(&d, "join budget"), "{d:#?}");
    sql("event | join budget | keep name, budget.category");
    let d = error("budget | keep category, event.budget.spent");
    assert_eq!(d.kind, "to_many_path");
    assert!(says(&d, "join event | join event.budget"), "{d:#?}");
}

#[test]
fn a_related_value_among_aggregates_suggests_a_group_key_first() {
    let d = error("budget | group : total = sum(spent), name = event.name");
    assert_eq!(d.kind, "navigate_in_group");
    assert!(d.fixes[0].contains("group event.name : "), "{d:#?}");
    sql("budget | group event.name : total = sum(spent)");
    let d = error("budget | group category : total = sum(spent), name = event.name");
    assert!(
        d.fixes[0].contains("group category, event.name : "),
        "{d:#?}"
    );
}

#[test]
fn a_per_row_aggregate_is_allowed_in_a_group_by_the_rows_key() {
    // Each group is one employee, so the count of its reports is one value.
    let s = sql("employees | group employee_id : n = count(employees_by_manager)");
    assert_eq!(
        s,
        "SELECT employees.employee_id, (SELECT COUNT(*) FROM employees AS employees_by_manager \
         WHERE employees_by_manager.manager_id = employees.employee_id) AS n \
         FROM employees GROUP BY employees.employee_id"
    );
    // Not when a group holds several rows.
    let d = error("employees | group name : n = count(employees_by_manager)");
    assert_eq!(d.kind, "per_row_in_group");
    assert!(says(&d, "derive"), "{d:#?}");
}

#[test]
fn an_aggregate_over_a_relationship_further_away_names_the_full_path() {
    let d = error("client | derive m = max(loan.amount) | keep client_id, m");
    assert!(says(&d, "max(disp.account.loan.amount)"), "{d:#?}");
    // Two paths of three hops mean different loans (the client's accounts, or
    // every account of the client's district): both are named, neither chosen.
    assert!(says(&d, "max(district.account.loan.amount)"), "{d:#?}");
    assert!(d.message.contains("more than one"), "{d:#?}");
    assert!(!d.message.contains("needs a `group`"), "{d:#?}");
    sql("client | derive m = max(disp.account.loan.amount) | keep client_id, m");
    // An expression over such a path: each use is named in full.
    let d = error("category | derive t = sum(order_items.qty * order_items.price) | keep id, t");
    assert!(says(&d, "product.order_items"), "{d:#?}");
    sql("category | derive t = sum(product.order_items.qty * product.order_items.price) | keep id, t");
    let d = error("client | derive n = count(loan) | keep client_id, n");
    assert!(says(&d, "count(disp.account.loan)"), "{d:#?}");
}

// ---- review round 1 ------------------------------------------------------------

#[test]
fn a_table_name_that_is_also_an_enclosing_rows_qualifier_is_not_read_as_the_inner_relationship() {
    // `team` is the enclosing row; team_attributes also reaches a `team` (by
    // team_api). Reading `team.league.name` through the inner row's link answers
    // about another team, silently: it is the enclosing team's league.
    let s = sql(
        "team | filter has(team_attributes | filter speed > 1 and team.league.name = 'L1') | keep id",
    );
    assert!(s.contains("league.id = team.league_id"), "{s}");
    assert!(!s.contains("team_attributes.team_api_id = team_2"), "{s}");
    // The enclosing row's own column still reads the enclosing row.
    let s = sql("team | filter has(team_attributes | filter team.long_name = 'x') | keep id");
    assert!(s.contains("team.long_name = 'x'"), "{s}");
}

#[test]
fn a_per_row_aggregate_whose_value_can_raise_stays_correlated() {
    // The grouped pass would evaluate the cast over every badge, also those of
    // users the filter left out: an error there fails the whole query.
    for p in [
        "users | filter name = 'a' | derive a = avg(cast(badges.points as num)) nulls: skip | keep id, a",
        "users | derive a = sum(badges.points / 2) nulls: skip | keep id, a",
        "users | derive a = count(badges where points / 2 > 1) | keep id, a",
        "users | derive a = max(substring(badges.label, 1, badges.points)) | keep id, a",
    ] {
        let s = sql(p);
        assert!(!s.contains("LEFT JOIN"), "{p}: {s}");
        assert!(s.contains("WHERE badges.userid = users.id"), "{p}: {s}");
    }
    // Arithmetic, comparisons, `??` and case over columns cannot raise.
    for p in [
        "users | derive a = sum(badges.points * 2 + 1) nulls: skip | keep id, a",
        "users | derive a = count(badges where (points ?? 0) > 1 and not earned is null) | keep id, a",
        "users | derive a = count(badges where points in (1, 2) or earned = 'x') | keep id, a",
    ] {
        let s = sql(p);
        assert!(s.contains("LEFT JOIN"), "{p}: {s}");
    }
}

#[test]
fn a_binding_does_not_carry_the_columns_its_keep_dropped() {
    let out = run("let x = budget | keep id, category\nx | sort spent desc");
    assert_eq!(out.errors()[0].kind, "unknown_column", "{:#?}", out.sql);
}

#[test]
fn an_int_argument_given_a_division_is_refused_with_div() {
    for p in [
        "comments | derive x = left(body, length(body) / 2) | keep x",
        "comments | derive x = substring(body, 1, length(body) / 2) | keep x",
        "comments | derive x = lpad(body, length(body) / 2) | keep x",
        "comments | derive x = make_date(2020, length(body) / 2, 1) | keep x",
    ] {
        let d = error(p);
        assert_eq!(d.kind, "type_mismatch", "{p}: {d:#?}");
        assert!(says(&d, "div("), "{p}: {d:#?}");
    }
    sql("comments | derive x = left(body, div(length(body), 2)) | keep x");
}

#[test]
fn a_group_key_that_divides_two_ints_is_refused() {
    let d = error("order_items | group h = qty / 2 : n = count()");
    assert_eq!(d.kind, "fractional_group_key", "{d:#?}");
    assert!(
        says(&d, "div(qty, 2)") && says(&d, "cast(qty as num) / 2"),
        "{d:#?}"
    );
    let d = error("order_items | derive h = qty / 2 | group h : n = count()");
    assert_eq!(d.kind, "fractional_group_key", "{d:#?}");
    // Stated either way, it is accepted; a plain derive stays true division.
    sql("order_items | group h = div(qty, 2) : n = count()");
    sql("order_items | group h = cast(qty as num) / 2 : n = count()");
    sql("order_items | derive h = qty / 2 | keep h");
}

#[test]
fn a_date_minus_a_time_and_literals_out_of_range() {
    let out = run("comments | derive t = day - at | keep t");
    assert!(out.errors().is_empty(), "{:#?}", out.diagnostics);
    assert_eq!(out.columns[0].ty, "timestamp");
    for lit in [
        "time '25:00'",
        "time '12:60'",
        "time '24:30'",
        "date '2026-02-30'",
        "date '2026-13-01'",
        "date '2026'",
        "timestamp '2026-01-01 24:30'",
    ] {
        let d = error(&format!("comments | derive x = {lit} | keep x"));
        assert_eq!(d.kind, "bad_literal", "{lit}: {d:#?}");
    }
    sql("comments | filter at < time '24:00' and day > date '2024-02-29' and at > time '23:59:59.5' | keep id");
}

// ---- review round 2 ------------------------------------------------------------

#[test]
fn an_enclosing_rows_table_name_is_not_read_as_the_inner_relationship_under_an_alias() {
    for p in [
        "team as t | filter has(team_attributes | filter speed > 1 and team.league.name = 'L1') | keep id",
        "let s = team | filter id > 0\ns | filter has(team_attributes | filter team.league.name = 'L1') | keep id",
    ] {
        let out = run(p);
        let errs = out.errors();
        assert!(!errs.is_empty(), "{p}: {:#?}", out.sql);
        assert_eq!(errs[0].kind, "outer_path", "{p}: {:#?}", errs[0]);
    }
    // The enclosing row's own columns are still read through its alias.
    sql("team as t | filter has(team_attributes | filter speed > 1 and t.long_name = 'x') | keep id");
}

#[test]
fn a_fractional_key_is_refused_only_in_a_group_that_buckets() {
    // distinct writes no group: nothing to say.
    sql("order_items | keep qty / 2 as h | distinct");
    // A key of the rows among the keys: each group is one row, no buckets.
    sql("order_items | group id, h = qty / 2 : n = count()");
    // A derived column names its own operands in the fix.
    let d = error("order_items | derive h = qty / 2 | group h : n = count()");
    assert_eq!(d.kind, "fractional_group_key");
    assert!(says(&d, "div(qty, 2)"), "{d:#?}");
}

#[test]
fn compact_and_other_forms_postgresql_reads_are_still_accepted() {
    for lit in [
        "date '19940303'",
        "date '2026-1-5'",
        "timestamp '2026-01-01 1030'",
        "timestamp '20260101 10:30'",
        "time '10:5'",
    ] {
        sql(&format!("comments | derive x = {lit} | keep x"));
    }
    for lit in ["date '19940230'", "date '2026-01'", "date '0000-01-01'"] {
        let d = error(&format!("comments | derive x = {lit} | keep x"));
        assert_eq!(d.kind, "bad_literal", "{lit}");
    }
}

#[test]
fn common_functions_that_cannot_raise_keep_the_join_form() {
    for p in [
        "users | derive a = count(badges where lower(label) like 'gold%') | keep id, a",
        "users | derive a = count(badges where upper(trim(label)) = 'X' and length(label) > 2) | keep id, a",
        "users | derive a = count(badges where label ilike '%x%' or char_length(label) = 1) | keep id, a",
        "users | derive a = count(badges where date_part('year', earned) = 2020) | keep id, a",
    ] {
        let s = sql(p);
        assert!(s.contains("LEFT JOIN"), "{p}: {s}");
    }
    // A pattern that is not a plain literal may end in an escape, which raises.
    let s = sql("users | derive a = count(badges where label like users.name) | keep id, a");
    assert!(!s.contains("LEFT JOIN"), "{s}");
}

#[test]
fn the_grouped_pass_reads_only_the_keys_the_rows_can_have() {
    // Few rows: the related rows are restricted to their keys.
    let s = sql("users | filter name = 'a' | derive n = count(badges) | keep id, n");
    assert!(
        s.contains(
            "FROM badges WHERE badges.userid IN (SELECT users.id FROM users WHERE users.name = 'a') GROUP BY badges.userid"
        ),
        "{s}"
    );
    // Nothing restricts the rows: no restriction either.
    let s = sql("users | derive n = count(badges) | keep id, n");
    assert!(!s.contains(" IN (SELECT"), "{s}");
    // A condition on an earlier aggregate is left out of the restriction (a
    // wider key set is still right), so the grouped passes do not nest.
    // (A condition is left out whole: `filter count(badges) > 1 and name = 'a'`
    // would restrict nothing.)
    let s = sql("users | filter name = 'a' | filter count(badges) > 1 | derive m = max(badges.points) nulls: skip | keep id, m");
    let i = s.rfind("IN (SELECT").expect(&s);
    let restriction = &s[i..s[i..].find(')').map(|j| i + j).unwrap()];
    assert!(!restriction.contains("_agg"), "{s}");
    assert!(restriction.contains("users.name = 'a'"), "{s}");
}
