//! The request to check an answer against its question
//! (`docs/design/coverage_step.md`). The checks find what is wrong with a query
//! whatever was asked; whether it does what was asked, only the model that has
//! the question can say. This is the text to send it. Nothing here calls a model.

use crate::run::RunOutput;

/// Rows shown in the text, as in the test of its wording.
pub const REVIEW_ROWS: usize = 8;

/// Each language has the wording that was tested for it: SQL a list of the
/// requirements, Pipette the plain question whether the program is right.
const SQL: &str = include_str!("review_sql.txt");
const PIPETTE: &str = include_str!("review_pipette.txt");
const LOOK: &str = "3. Look at the rows above: could they be the answer? Think of a sign, an empty cell, a row too many or too few, a first period without the one before it.\n";

/// The longest a cell is in the text, in characters.
const CELL: usize = 60;

/// The text that asks a model to check `out` against the question it answered,
/// with the first `rows` rows of the answer (0: only their number and the
/// column names). `sql` says the model wrote SQL, not Pipette.
///
/// `None` where there is no one good answer to check: a withheld, rejected or
/// failed one has something to mend already, and `fork` and `readings` have
/// several answers.
pub fn review_text(out: &RunOutput, sql: bool, rows: usize) -> Option<String> {
    if out.status != "ok" || !out.branches.is_empty() || out.readings.is_some() {
        return None;
    }
    let n = out.row_count;
    let count = format!("{n} row{}", if n == 1 { "" } else { "s" });
    let names: Vec<String> = out.columns.iter().map(|c| one_line(&c.name)).collect();
    let names = names.join(" | ");
    let shown = &out.rows[..rows.min(out.rows.len())];
    let (table, look) = if n > 0 && out.columns.is_empty() {
        (String::new(), "")
    } else if shown.is_empty() && n > 0 {
        (format!("Its columns: {names}"), "")
    } else if shown.is_empty() {
        (String::new(), if rows > 0 { LOOK } else { "" })
    } else {
        let head = if shown.len() == n {
            "The rows".to_string()
        } else {
            format!("The first {}", shown.len())
        };
        let lines: Vec<String> = shown
            .iter()
            .map(|r| r.iter().map(cell).collect::<Vec<_>>().join(" | "))
            .collect();
        (format!("{head}:\n\n{names}\n{}", lines.join("\n")), LOOK)
    };
    let note = unsaid(&out.unsaid, if sql { "query" } else { "program" });
    // The rows go in last: a cell may hold anything, `{{COUNT}}` too.
    let text = if sql { SQL } else { PIPETTE }
        .replace("{{LOOK}}", look)
        .replace("{{COUNT}}", &count)
        .replace("{{NOTE}}", &note);
    let text = if table.is_empty() {
        text.replace(" {{ROWS}}", "")
    } else {
        text.replace("{{ROWS}}", &table)
    };
    Some(text)
}

/// What the program or query leaves unsaid of the catalog's `choices`, in the words that
/// were tested, or nothing.
fn unsaid(choices: &[(String, String)], what: &str) -> String {
    if choices.is_empty() {
        return String::new();
    }
    let list: Vec<String> = choices
        .iter()
        .map(|(name, covers)| format!("- {}: {}", one_line(name), one_line(covers)))
        .collect();
    format!(
        "The {what} does not say which of these it is about, so its answer covers all of them:\n\n\
         {}\n\n\
         If the question is about only some of them, the {what} needs that condition. If it is about all of them, nothing is missing here.\n\n",
        list.join("\n")
    )
}

fn cell(v: &Option<String>) -> String {
    match v {
        None => "NULL".to_string(),
        Some(v) => one_line(&v.chars().take(CELL).collect::<String>()),
    }
}

/// A line break in a cell would read as another row.
fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}
